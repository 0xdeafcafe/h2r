//! The sound editor, the document of a `snd!` tag
//! (docs/apps/studio/studio-redesign.md, "The sound editor"): the tag
//! page's **Wave** tab, drawing the sound of the tab's own address, read
//! on a worker (`App::sound_read`; a spinner line and the shape of what
//! comes while it reads), or with no map that holds it read from the
//! source map that does ([`held`]). The sound's facts, a table of its
//! permutations with the levels `sound.measure` gives each ([`permutations`]),
//! the picked one's waveform, **Play** and
//! **Stop**, a click on the waveform to play from there, and under the
//! waveform the permutation's mouth curve as a filled track on the same
//! time axis — read even when the audio itself cannot be decoded. A drag
//! on the track redraws the curve (one stroke, one step of the sound's
//! document), **From the sound** fills it from the sound's loudness at the
//! window's gain and smoothing, **Revert** gives the file's back, and
//! **Undo** takes the document's newest step back, a redraw or a field's
//! write, as Cmd+Z does (`Action::UndoDoc`,
//! docs/apps/studio/studio-flow.md, "Shared patterns"). The redraws are
//! `App::sound_mouth_*` ([`crate::app::sound_mouth`]), which `sound.mouth`
//! shares, and save with the map.
//! Decoding and playing are the app's ([`crate::app::audition`]); the
//! agent API's `sound.read`, `sound.play` and `sound.mouth` use the same
//! calls.
//!
//! Only takes with mouth ticks show the **Actor** row. The face
//! draws beside the track and its keys (under them in a narrow window),
//! its mouth at the weight the curve gives at the playhead
//! ([`super::lipsync_face`], docs/apps/studio/rich-editors.md, "Lipsync
//! face").
//!
//! Under all that, for speech alone ([`is_dialogue`]), the **Lines** pane
//! (`ui::voices::lines::sound_pane`) holds the **New line** draft
//! (`ui::voices::new_line`: voice, setup, the
//! Chat's variants, three takes, Keep) and the batch's rows whose target
//! is this sound, whose said line's waveform draws under the sound's own
//! on the same axis.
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
//! Under the mouth track, the lipsync keys and mouth-shape glyphs
//! ([`super::lipsync`]).
//!
//! The window is one scrolling body. The waveform and the mouth track
//! have heights of their own; they never take the leftover height.
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use map::TagId;
use tags::sound::MOUTH_HZ;

use crate::app::audition::{Clip, HeldRead, SoundError, SoundInfo, SoundRead, SoundRow};
use crate::app::mixes::MixAction;
use crate::app::tag_doc::Access;
use crate::app::{Action, App, Doc};
use tags::repo::TagKey;
use crate::theme::{self, icon};
use crate::viewport::Gpu;
use super::controls;

/// The map shown and the tag.
type Key = (Option<String>, TagId);

/// The waveform's height, pixels.
const WAVE_HEIGHT: f32 = 96.0;
/// The mouth track's height, pixels.
const MOUTH_HEIGHT: f32 = 48.0;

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
    mouth: Option<((Key, (usize, usize)), Result<Option<Arc<[u8]>>, SoundError>)>,
    peaks: Option<((Key, (usize, usize), usize), Vec<[i16; 2]>)>,
    problem: Option<String>,
    pub(super) face: super::lipsync_face::FaceUi,
    /// The curve being drawn (one stroke), and the last tick the stroke
    /// touched.
    draft: Option<(Vec<u8>, usize)>,
    /// **From the sound**'s gain and smoothing.
    gain: f32,
    smoothing: f32,
    /// The part of the permutation selected on the waveform, ms, and the
    /// press a drag started from (ms, pointer x).
    selection: Option<(u64, u64)>,
    anchor: Option<(u64, f32)>,
    /// **Loop**: play repeats the selection, or the whole permutation.
    looping: bool,
    /// What the last replace wrote.
    note: Option<String>,
    keys: super::lipsync::KeysUi,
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
        self.draft = None;
        self.mouth = None;
        self.keys.reset_take();
        self.face.reset_take();
    }

    fn voiced(&self) -> Option<Arc<[u8]>> {
        let (_, Ok(Some(curve))) = self.mouth.as_ref()? else { return None };
        (!curve.is_empty()).then(|| Arc::clone(curve))
    }

    /// The window's state with **From the sound**'s numbers at their
    /// defaults.
    pub fn new() -> Self {
        Self { gain: 1.0, smoothing: 0.3, keys: super::lipsync::KeysUi::new(), ..Self::default() }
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
fn rail_words(l: &crate::api::sound_measure::meter::Levels) -> String {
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
pub fn shown_id(app: &App, key: &TagKey) -> Option<TagId> {
    let doc = app.shown_tags();
    let id = crate::app::tag_api::find_tag(doc, &::workspace::edits::key_text(key))?;
    doc.tag(id).filter(|t| !matches!(t.access, Access::None(_))).map(|t| t.id)
}

/// The Wave tab of sound `key`: the tag of the tab's own address, never
/// the selection or the front tab (a New line's map reads, another tab,
/// or a browse must not take it away). Something is always drawn: the
/// sound, its read in progress, or why it can't be read.
pub fn window(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut SoundUi, key: &TagKey) {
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
            body(ui, app, gpu, st, id, (app.shown_map_name().map(str::to_owned), id));
            // The sound's own lines: new takes the voice that says its
            // path makes, under the sound's waveform on one axis
            // (docs/apps/studio/studio-flow.md, "Voices and the announcer").
            // Only speech has them: a dialogue class or a voiced take,
            // or a sound with lines or a draft already started.
            let speech = match (&st.info, &st.rows) {
                (Some((_, Ok(info))), Some((_, Ok(rows)))) => is_dialogue(info, rows),
                (Some((_, Ok(info))), _) => is_dialogue(info, &[]),
                _ => false,
            };
            let started = !app.sound_lines(&key.path).is_empty()
                || app.voices.new_lines.drafts.iter().any(|d| d.from_tag.as_deref() == Some(key.path.as_str()));
            if !speech && !started {
                return;
            }
            let original = st
                .clip
                .as_ref()
                .and_then(|c| c.1.as_ref().ok())
                .map(|c| c.duration_ms());
            super::voices::lines::sound_pane(ui, app, &key.path, original);
        });
    drop(pad);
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
fn held(ui: &Ui, app: &mut App, st: &mut SoundUi, key: &TagKey) {
    let sound = match app.sound_held(key) {
        HeldRead::Reading { ms } => {
            reading(ui, "the source's maps", ms);
            return;
        }
        HeldRead::Failed(e) => {
            super::states::failed(ui, "The sound could not be read", e.to_string());
            if controls::action(ui, "Try again", "sound-held-again") {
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
        let play = row.primary_action_off("Play draft", "draft-play", None);
        let looping = row.action_off("Loop draft", "draft-loop", None);
        let stop = row.action_off("Stop", "draft-stop", (!app.sound_state().playing).then_some("Nothing is playing"));
        let tracks = row.action_off("Edit on tracks", "draft-tracks", None);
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

/// **Edit on tracks**, **Replace…**, **Play replacement** and **Preview in
/// game**.
fn replace_row(ui: &Ui, app: &mut App, st: &mut SoundUi, id: TagId) {
    let (range, permutation) = st.pick;
    let ready = super::preview_switch::in_game(app, Some(Doc::Tag(id)));
    let replacement = app.sound_replacement(id, range, permutation);
    let (tracks, replace, listen, preview) = controls::action_group(ui, |row| {
        let tracks = row.action_off("Edit on tracks", "sound-tracks", None);
        let replace = row.action_off("Replace…", "sound-replace", None);
        let listen = replacement.is_some() && row.action_off("Play replacement", "sound-replacement", None);
        let preview = row.action_off("Preview in game", "sound-in-game", ready.as_ref().err().map(String::as_str));
        (tracks, replace, listen, preview)
    });
    if tracks {
        app.dispatch(Action::Mix(MixAction::Sound { tag: id, range, permutation }));
    }
    if replace
        && let Some(path) = crate::ui::file_dialog::FileDialog::new()
            .set_title("Replace this permutation with a WAV or FLAC file")
            .add_filter("Audio", &["wav", "flac"])
            .pick_file()
    {
        st.note = None;
        match app.sound_replace(id, range, permutation, &path, 0.0, None, None) {
            Ok(r) => {
                st.problem = None;
                st.note = Some(format!(
                    "replaced in {} ({}): {} permutations as Xbox ADPCM when the package builds",
                    r.package, r.patch, r.permutations
                ));
            }
            Err(e) => st.problem = Some(e),
        }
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
            if let Some(t) = tip
                && ui.is_item_hovered()
            {
                ui.tooltip_text(t);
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
                if ui.is_item_hovered() {
                    ui.tooltip_text(why);
                }
            }
        }
        cell(&c.peak, c.peak_tip.as_deref());
        ui.table_next_column();
        ui.align_text_to_frame_padding();
        if let Some(tip) = &c.clipped {
            ui.text_colored(theme::WARN, format!("{} Clipped", icon::ALERT));
            if ui.is_item_hovered() {
                ui.tooltip_text(tip);
            }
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

fn body(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut SoundUi, id: TagId, key: Key) {
    // The read runs on a worker (`App::sound_read`): until it lands the
    // tab draws its shape and what it reads, never an empty page.
    match app.sound_read(id) {
        SoundRead::Reading { map, ms } => {
            reading(ui, &map, ms);
            return;
        }
        SoundRead::Failed(e) => {
            super::states::failed(ui, "The sound could not be read", e.to_string());
            if controls::action(ui, "Try again", "sound-read-again") {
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
            if controls::action(ui, "Try again", "sound-info") {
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
        st.clip = Some((ck.clone(), app.sound_clip(id, range, permutation)));
    }
    // Read each frame: a redraw (here or by the API) shows at once.
    st.mouth = Some((ck, app.sound_mouth(id, range, permutation)));
    let clip = match st.clip.as_ref().map(|c| &c.1) {
        Some(Ok(clip)) => Some(clip.clone()),
        Some(Err(e)) => {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
            if controls::action(ui, "Try again", "sound-clip") {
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
        ui.invisible_button("##sound-wave", [width, WAVE_HEIGHT]);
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
            if controls::action(ui, "Stop", "sound-stop") {
                app.sound_stop();
            }
        } else if controls::action(ui, &format!("{} Play", icon::SOUND), "sound-play") {
            let from = st.selection.map_or(0, |s| s.0);
            play_from(app, st, id, from, duration);
        }
        crate::ui::controls::same_line_with_room(ui, crate::ui::controls::switch_width(ui, "Loop"));
        crate::ui::controls::toggle(ui, "Loop", "sound-loop", &mut st.looping);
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
            if controls::action(ui, "Clear", "sound-sel-clear") {
                st.selection = None;
            }
        }
    }
    replace_row(ui, app, st, id);

    // Effects and unvoiced takes need neither a character lookup nor a GPU
    // allocation. A read failure still belongs to the selected take.
    let Some(curve) = st.voiced() else {
        st.face.clear(gpu);
        if let Some((_, Err(error))) = &st.mouth {
            crate::ui::states::failed(ui, "The mouth curve could not be read", error.to_string());
        }
        if let Some(p) = &st.problem {
            crate::ui::states::failed(ui, "The sound was not changed", p);
        }
        return;
    };

    // The actor, then the mouth track and its keys with the actor's face
    // beside them, or under them when the window is narrow
    // (docs/apps/studio/rich-editors.md, "Lipsync face").
    theme::section_gap(ui);
    let actor = super::lipsync_face::actor_row(ui, app, gpu, &mut st.face, id);
    let column = if actor.is_some() { super::lipsync_face::beside(width) } else { 0.0 };
    let track_w = if column > 0.0 { width - column - super::lipsync_face::GAP } else { width };
    let top = ui.cursor_screen_pos();
    let playhead = here.then_some(state.position_ms);
    let drawn = mouth(ui, app, st, id, (range, permutation), clip.as_deref(), playhead, track_w);
    if let Some(p) = &st.problem {
        crate::ui::states::failed(ui, "The sound was not changed", p);
    }
    let Some(actor) = actor else {
        st.face.clear(gpu);
        ui.text_disabled("Choose an actor to preview lip sync.");
        return;
    };
    let curve = drawn.as_deref().unwrap_or(&curve);
    let playing = heard.then_some(state.position_ms);
    if column > 0.0 {
        let left_bottom = ui.cursor_screen_pos()[1];
        ui.set_cursor_screen_pos([top[0] + track_w + super::lipsync_face::GAP, top[1]]);
        ui.group(|| super::lipsync_face::face(ui, app, gpu, &mut st.face, actor, curve, playing, column));
        let right_bottom = ui.item_rect_max()[1];
        ui.set_cursor_screen_pos([top[0], left_bottom.max(right_bottom)]);
        ui.dummy([0.0, 0.0]);
    } else {
        super::lipsync_face::face(ui, app, gpu, &mut st.face, actor, curve, playing, width.min(720.0));
    }
}

/// Place another button on the track's row only when it fits beside the face.
pub(super) fn track_same_line(ui: &Ui, edge: f32, label: &str) {
    let width = ui.calc_text_size(label)[0] + 2.0 * ui.clone_style().frame_padding()[0];
    if ui.item_rect_max()[0] + ui.clone_style().item_spacing()[0] + width <= edge {
        ui.same_line();
    }
}

/// The mouth track (one filled column per 30 Hz tick, the playhead over
/// it, a drag redraws it), its buttons and the lipsync keys, `width` wide.
/// Gives the curve as drawn this frame when a stroke or a key drag is
/// under way.
#[allow(clippy::too_many_arguments)]
fn mouth(
    ui: &Ui,
    app: &mut App,
    st: &mut SoundUi,
    id: TagId,
    (range, permutation): (usize, usize),
    clip: Option<&Clip>,
    playhead: Option<u64>,
    width: f32,
) -> Option<Vec<u8>> {
    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    // The mouth track, under the waveform on the same time axis: one
    // filled column per 30 Hz tick, the playhead over it, a drag redraws it.
    // Show a readable track even when the audio cannot be decoded.
    let mouth = match st.mouth.as_ref().map(|m| &m.1) {
        Some(Ok(m)) => m.clone(),
        Some(Err(e)) => {
            crate::ui::states::failed(ui, "The mouth curve could not be read", e.to_string());
            return None;
        }
        None => return None,
    };
    if let Some(curve) = mouth {
        let ticks = curve.len();
        let curve_ms = ticks as u64 * 1000 / u64::from(MOUTH_HZ);
        // The sound's length when the clip is decoded, the curve's own
        // when it is not.
        let span = clip.as_ref().map_or(curve_ms, |c| c.duration_ms()).max(1);
        ui.text_disabled(format!(
            "mouth  {} ticks at {MOUTH_HZ} Hz{}",
            ticks,
            if app.sound_mouth_is_edited(id, range, permutation) { "  redrawn, not saved" } else { "" }
        ));
        let origin = ui.cursor_screen_pos();
        // Drawing: hold the button and drag along the track. The stroke
        // shows as it goes and is one write, one undo step, on release.
        ui.invisible_button("##mouth-draw", [width, MOUTH_HEIGHT]);
        let drawing = ui.is_item_active() && ui.is_mouse_down(MouseButton::Left);
        let tick_w = 1000.0 / MOUTH_HZ as f32 / span as f32 * width;
        if drawing {
            let [mx, my] = ui.io().mouse_pos();
            let tick = (((mx - origin[0]) / tick_w) as isize).clamp(0, ticks as isize - 1) as usize;
            let level = ((1.0 - (my - origin[1]) / MOUTH_HEIGHT).clamp(0.0, 1.0) * 255.0).round() as u8;
            let (draft, last) = st.draft.get_or_insert_with(|| (curve.to_vec(), tick));
            let (lo, hi) = (tick.min(*last), tick.max(*last));
            for t in lo..=hi {
                draft[t] = level;
            }
            *last = tick;
        } else if let Some((draft, _)) = st.draft.take() {
            match app.sound_mouth_write(id, range, permutation, &draft) {
                Ok(_) => st.problem = None,
                Err(e) => st.problem = Some(e.to_string()),
            }
        }
        let draft = st.draft.as_ref().map(|(d, _)| d.clone());
        let shown: &[u8] = st.draft.as_ref().map_or(&curve[..], |(d, _)| d.as_slice());
        let dl = ui.get_window_draw_list();
        dl.add_rect(
            origin,
            [origin[0] + width, origin[1] + MOUTH_HEIGHT],
            theme::RAISED,
        )
        .filled(true)
        .build();
        let base = origin[1] + MOUTH_HEIGHT;
        for (tick, &aperture) in shown.iter().enumerate() {
            let x = origin[0] + tick as f32 * tick_w;
            let top = base - f32::from(aperture) / 255.0 * MOUTH_HEIGHT;
            dl.add_rect([x, top], [x + tick_w, base], theme::OK)
                .filled(true)
                .build();
        }
        if let Some(position) = playhead
            && span > 0
        {
            let at = origin[0] + (position.min(span) as f32 / span as f32) * width;
            dl.add_rect(
                [at, origin[1]],
                [at + 2.0, origin[1] + MOUTH_HEIGHT],
                theme::WIDGET_FOCUS,
            )
            .filled(true)
            .build();
        }
        drop(dl);
        // From the sound: the curve of the sound's own loudness.
        let decoded = clip.is_some();
        // ImGui draws the label after the slider; leave it room within the track.
        for (label, value, max) in [
            ("Gain##mouth-gain", &mut st.gain, 4.0),
            ("Smoothing##mouth-smooth", &mut st.smoothing, 0.95),
        ] {
            let text = label.split("##").next().unwrap_or(label);
            let label_w = ui.calc_text_size(text)[0] + ui.clone_style().item_inner_spacing()[0];
            ui.set_next_item_width((width - label_w).max(1.0));
            ui.slider_f32(label, value, 0.0, max);
        }
        // The actor may own the right half of the pane. Wrap against the
        // track, not the full window.
        let redrawn = app.sound_mouth_is_edited(id, range, permutation);
        let (can_undo, _) = app.doc_can(Doc::Tag(id));
        theme::placed_pane(
            ui, "##mouth-actions", ui.cursor_screen_pos(), [width, 0.0],
            dear_imgui_rs::WindowFlags::empty(),
            dear_imgui_rs::ChildFlags::AUTO_RESIZE_Y | dear_imgui_rs::ChildFlags::ALWAYS_AUTO_RESIZE,
            || controls::action_group(ui, |row| {
                if row.action_off("From the sound", "mouth-from", (!decoded).then_some("Audio could not be decoded")) {
                    st.problem = app.sound_mouth_from_sound(id, range, permutation, st.gain, st.smoothing)
                        .err().map(|error| error.to_string());
                }
                if row.action_off("Revert", "mouth-revert", (!redrawn).then_some("This take uses its original mouth curve")) {
                    st.problem = app.sound_mouth_revert(id, range, permutation).err().map(|error| error.to_string());
                }
                if row.action_off("Undo", "mouth-undo", (!can_undo).then_some("No sound edits to undo")) {
                    app.dispatch(Action::UndoDoc(Doc::Tag(id)));
                }
            }),
        );
        let name = app.shown_tags().tag(id).map(|t| t.name.clone()).unwrap_or_default();
        let keys = super::lipsync::keys(ui, app, &mut st.keys, id, &name, (range, permutation), width, tick_w, decoded);
        // The face shows the curve as drawn this frame: a stroke, else a
        // key being dragged.
        return draft.or(keys);
    }
    None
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
        let mut st = SoundUi::new();
        st.note = Some("replaced in a package".into());
        st.problem = Some("old error".into());
        st.selection = Some((10, 20));
        st.anchor = Some((10, 1.0));
        st.draft = Some((vec![42], 0));
        st.select_take((1, 2));
        assert_eq!(st.pick, (1, 2));
        assert!(st.note.is_none() && st.problem.is_none() && st.selection.is_none());
        assert!(st.anchor.is_none() && st.draft.is_none());
    }

    #[test]
    fn only_a_take_with_mouth_ticks_has_a_character_preview() {
        let mut st = SoundUi::new();
        let slot = ((None, TagId(7)), (0, 0));
        assert!(st.voiced().is_none());
        st.mouth = Some((slot.clone(), Ok(None)));
        assert!(st.voiced().is_none());
        st.mouth = Some((slot.clone(), Ok(Some(Arc::from([])))));
        assert!(st.voiced().is_none());
        // A flat curve is still editable and can be redrawn.
        st.mouth = Some((slot, Ok(Some(Arc::from([0, 0])))));
        assert!(st.voiced().is_some());
        st.select_take((0, 1));
        assert!(st.voiced().is_none());
    }

    /// Draw the same voiced track and controls in one frame: each painter must
    /// release its draw list before the next painter or custom toggle uses it.
    #[test]
    fn voiced_take_draws_mouth_keys_and_toggles() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([1000.0, 900.0], 1.0) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2s-sound-draw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(
            &dir, crate::api::sound::tests::mouth_map(), tag_tests::registry(),
        );
        app.audition.headless = true;
        app.dispatch(Action::OpenAsset { asset: format!("tag:{SND}"), map: None });
        let (id, _) = target(&app).unwrap();
        let mut st = SoundUi::new();
        assert!(!app.lipsync_read(id, 0, 0, None).unwrap().curve.is_empty());
        st.mouth = Some((((None, id), (0, 0)), app.sound_mouth(id, 0, 0)));
        let clip = app.sound_clip(id, 0, 0).ok();
        h.draw(|ui| {
            ui.window("Sound test").size([900.0, 800.0], dear_imgui_rs::Condition::Always).build(|| {
                let origin = ui.cursor_screen_pos();
                ui.dummy([400.0, WAVE_HEIGHT]);
                draw_waveform(ui, origin, 400.0, &[[0, 1000]]);
                crate::ui::controls::toggle(ui, "Loop", "sound-loop", &mut st.looping);
                mouth(ui, &mut app, &mut st, id, (0, 0), clip.as_deref(), Some(0), 400.0);
            });
        }).unwrap();
        let _ = std::fs::remove_dir_all(dir);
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

    /// Only speech has the Lines pane: a dialogue class, or a voiced
    /// take. A weapon's fire has none.
    #[test]
    fn only_speech_has_the_lines_pane() {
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
