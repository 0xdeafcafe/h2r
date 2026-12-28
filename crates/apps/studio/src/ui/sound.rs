//! The Sound document's disc reader. The worker resolves the sound gestalt,
//! decodes its chunks and measures its takes. The panes share one answer,
//! including when the sound comes from a different map.

use std::sync::Arc;
use dear_imgui_rs::Ui;
use map::TagId;
use tags::repo::TagKey;
use crate::app::audition::{Clip, SoundInfo, SoundRead, SoundRow};
#[cfg(feature = "native")]
use crate::app::mixes::MixAction;
#[cfg(feature = "native")]
use crate::ui::kit::waveform::Band;
use crate::app::tag_doc::Access;
use crate::app::{Action, App};
#[cfg(feature = "native")]
use crate::app::{Doc, audition::HeldRead};
use crate::ui::kit::{tips, words};

pub(crate) fn group(group: map::FourCC) -> bool {
    matches!(&group.0, b"snd!" | b"lsnd" | b"udlg")
}

pub(in crate::ui) type Take = (usize, usize);

pub(in crate::ui) struct Bank {
    pub info: SoundInfo,
    pub rows: Vec<SoundRow>,
    pub clips: Vec<Result<Arc<Clip>, String>>,
    pub thumbnails: Vec<Vec<[i16; 2]>>,
    /// The map that supplied a read-only audition, if different.
    pub held: Option<String>,
}

impl Bank {
    fn new(info: SoundInfo, rows: Vec<SoundRow>, clips: Vec<Result<Arc<Clip>, String>>, held: Option<String>) -> Self {
        let thumbnails = clips.iter().map(|c| c.as_ref().map(|c| c.peaks(192)).unwrap_or_default()).collect();
        Self { info, rows, clips, thumbnails, held }
    }

    pub fn first(&self) -> Option<Take> {
        let n = self.clips.iter().position(|c| c.as_ref().is_ok_and(|c| c.rate > 0 && c.channels > 0 && c.frames() > 0)).unwrap_or(0);
        self.rows.get(n).map(|r| (r.range, r.permutation))
    }

    pub fn at(&self, pick: Take) -> Option<usize> {
        self.rows.iter().position(|r| (r.range, r.permutation) == pick)
    }

    pub fn clip(&self, pick: Take) -> Result<&Clip, &str> {
        let n = self.at(pick).ok_or("This sound has no takes")?;
        let clip = self.clips[n].as_deref().map_err(String::as_str)?;
        if clip.rate == 0 || clip.channels == 0 || clip.frames() == 0 { return Err("This take has no playable samples"); }
        Ok(clip)
    }
}

/// A temporary read never becomes a cached error.
pub(in crate::ui) enum Read {
    Loading(String),
    Failed(String),
    Ready(Arc<Bank>),
}

pub(in crate::ui) fn read(app: &mut App, id: TagId) -> Read {
    match app.sound_read_all(id) {
        SoundRead::Reading { map, .. } => return Read::Loading(format!("Reading the sound from {map}")),
        SoundRead::Failed(e) => {
            // The browser may have the header but no decoder for the first
            // take. Keep its settings and the other takes available.
            #[cfg(feature = "native")]
            return Read::Failed(e.to_string());
            #[cfg(not(feature = "native"))]
            if app.sound_info(id).is_err() {
                return Read::Failed(e.to_string());
            }
        }
        SoundRead::Ready { .. } => {}
    }
    let info = match app.sound_info(id) {
        Ok(info) => info,
        Err(e) => return Read::Failed(e.to_string()),
    };
    let rows = match app.sound_rows(id) {
        Ok(rows) => rows,
        Err(e) => return Read::Failed(e.to_string()),
    };
    let mut clips = Vec::with_capacity(rows.len());
    for r in &rows {
        let clip = match &r.levels {
            Ok(_) => app.sound_clip(id, r.range, r.permutation).map_err(|e| e.to_string()),
            Err(why) => Err(why.clone()),
        };
        if clip.as_ref().is_err_and(|e| crate::app::art_reads::is_reading(e)) {
            return Read::Loading("Reading the takes".into());
        }
        clips.push(clip);
    }
    Read::Ready(Arc::new(Bank::new(info, rows, clips, None)))
}

#[cfg(feature = "native")]
pub(in crate::ui) fn held(app: &mut App, key: &TagKey) -> Read {
    let sound = match app.sound_held(key) {
        HeldRead::Reading { .. } => return Read::Loading("Looking for the sound in the other maps".into()),
        HeldRead::Failed(e) => return Read::Failed(e.to_string()),
        HeldRead::Ready { sound, .. } => sound,
    };
    let rows = sound.takes.iter().map(|t| SoundRow {
        range: t.range,
        permutation: t.permutation,
        encoded_bytes: sound.info.ranges[t.range][t.permutation].encoded_bytes,
        levels: t.clip.as_ref().map(|c| audio::meter::measure(&c.pcm, c.channels, c.rate)).map_err(Clone::clone),
        mouth_ticks: None,
    }).collect();
    let clips = sound.takes.into_iter().map(|t| t.clip).collect();
    Read::Ready(Arc::new(Bank::new(sound.info, rows, clips, Some(sound.map))))
}

#[cfg(not(feature = "native"))]
pub(in crate::ui) fn held(_: &mut App, _: &TagKey) -> Read {
    Read::Failed("Open a level that contains this sound to hear its takes in the browser".into())
}

pub struct SoundUi {
    pub(in crate::ui) pick: Take,
    pub(in crate::ui) problem: Option<String>,
    pub(in crate::ui) note: Option<String>,
    pub(in crate::ui) span: crate::ui::kit::timeline::Span,
    pub(in crate::ui) looping: bool,
    pub(in crate::ui) playing_from: Option<f32>,
}

impl Default for SoundUi {
    fn default() -> Self {
        Self {
            pick: (0, 0), problem: None, note: None, looping: false, playing_from: None,
            span: crate::ui::kit::timeline::Span::sweeping(),
        }
    }
}

impl SoundUi {
    pub(in crate::ui) fn select_take(&mut self, pick: Take) {
        self.pick = pick;
        self.problem = None;
        self.note = None;
        self.span = crate::ui::kit::timeline::Span::sweeping();
        self.playing_from = None;
    }
}

#[cfg(feature = "native")]
const WAVE_HEIGHT: f32 = 96.0;

/// `m:ss.t` of `ms`.
#[cfg(feature = "native")]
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
pub fn shown_id(app: &App, key: &TagKey) -> Option<TagId> {
    let doc = app.shown_tags();
    let id = crate::app::tag_api::find_key(doc, key)?;
    doc.tag(id).filter(|t| !matches!(t.access, Access::None(_))).map(|t| t.id)
}

// The outer dispatchers still name these entries. Sound claims primary
// before either dispatcher, including in the browser.
#[cfg(feature = "native")]
pub fn window(ui: &Ui, app: &mut App, st: &mut SoundUi, key: &TagKey) {
    if let Some(id) = shown_id(app, key) {
        page(ui, app, st, id);
    }
}

pub(in crate::ui) fn page(ui: &Ui, app: &mut App, _: &mut SoundUi, id: TagId) {
    match read(app, id) {
        Read::Loading(step) => crate::ui::states::loading_step(ui, &step),
        Read::Failed(why) => crate::ui::states::failed(ui, "Cannot read this sound", why),
        Read::Ready(bank) => {
            let Some(take) = bank.first() else { return words::wrapped(ui, "This sound contains no takes.") };
            match bank.clip(take) {
                Ok(c) => crate::ui::kit::waveform::Band::Editor.show(ui, &c.peaks(512), [ui.content_region_avail()[0], 96.0]),
                Err(why) => crate::ui::states::failed(ui, "Cannot read this take", why),
            }
        }
    }
}

/// The way to the Voice screen, with a line started beside sound `tag`.
#[cfg(feature = "native")]
pub(in crate::ui) fn new_line(ui: &Ui, app: &mut App, tag: &str) {
    crate::ui::kit::words::section_gap(ui);
    let off = crate::app::links::voice_of(tag).is_none().then_some("No voice here says this sound: make one on the Voice screen, with this sound's folder");
    if tips::told(ui, crate::ui::kit::button::action_off(ui, "Make a new line", "sound-new-line", off), "Goes to the Voice screen to make speech in this character's voice")
        && let Err(why) = app.new_line_beside(tag)
    {
        app.error(why.readable());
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
    words::body(ui, format!("{} Hz · {} channels · {}", clip.rate, clip.channels, clock(clip.duration_ms())));
    let width = ui.content_region_avail()[0].max(1.0);
    Band::Editor.show(ui, peaks, [width, WAVE_HEIGHT]);
    words::muted(ui, "Source waveform · playback includes saved edits");
    let (play, looping, stop, tracks) = crate::ui::kit::bar::action_group(ui, |row| {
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


/// What plays sound `id` in the running game, or why it cannot.
#[cfg(feature = "native")]
pub(in crate::ui) fn in_game(app: &App, id: TagId) -> Result<Action, String> {
    super::preview_switch::in_game(app, Some(Doc::Tag(id)))
}

#[cfg(not(feature = "native"))]
pub(in crate::ui) fn in_game(_: &App, _: TagId) -> Result<Action, String> {
    Err("Not in the browser: the page runs no game beside the sound".to_owned())
}

/// The key that does it.
#[cfg(feature = "native")]
pub(in crate::ui) fn in_game_key(app: &App, id: TagId) -> tips::Bound {
    super::preview_switch::key(app, Doc::Tag(id))
}

#[cfg(not(feature = "native"))]
pub(in crate::ui) fn in_game_key(_: &App, _: TagId) -> tips::Bound {
    tips::Bound::None
}

/// Asks for the file that takes the picked permutation's place.
#[cfg(feature = "native")]
pub(in crate::ui) fn pick_replacement(app: &mut App, st: &mut SoundUi, id: TagId) {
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
pub(in crate::ui) fn pick_replacement(app: &mut App, st: &mut SoundUi, id: TagId) {
    let (range, permutation) = st.pick;
    app.pick_level_sound(id, crate::app::level_sound::SoundFor::Take { range, permutation });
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
        st.span.head = 1.0;
        st.playing_from = Some(0.5);
        st.select_take((1, 2));
        assert_eq!(st.pick, (1, 2));
        assert!(st.note.is_none() && st.problem.is_none() && st.playing_from.is_none());
        assert_eq!(st.span.head, 0.0);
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
