//! `sound.*` over the scenario crate's invented cache, given an invented
//! `snd!` and `ugh!` and 600 invented ADPCM blocks (no game data).
use std::path::PathBuf;

use map::FourCC;
use scenario_edit::fixture::{self, INDEX, META, META_FILE, put};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::api::{Api, Reply};
use crate::app::tag_tests;

const BLOCKS: usize = 600;
const DATA_AT: usize = 0x3300;
const SND: &str = r"snd!:objects\test\blaster";
const SIZE: u32 = BLOCKS as u32 * 36;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-sound-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn retag(b: &mut [u8], slot: usize, class: &[u8; 4]) {
    let groups = INDEX + 32;
    let tags = groups + 4 * 12;
    put(b, groups + slot * 12, FourCC(*class).as_u32());
    put(b, tags + slot * 16, FourCC(*class).as_u32());
}

/// The fixture with its weapon tag made a `snd!` of mono 22.05 kHz Xbox
/// ADPCM (600 blocks, 38,400 frames, one range, one permutation, one
/// chunk) and its collection tag the `ugh!` gestalt.
pub(crate) fn sound_map() -> Vec<u8> {
    let mut b = fixture::fixture();
    b.resize(0x9000, 0);
    put(&mut b, 8, 0x9000);
    retag(&mut b, 2, b"snd!");
    retag(&mut b, 3, b"ugh!");
    let tags = INDEX + 32 + 4 * 12;
    put(&mut b, tags + 2 * 16 + 12, 0x14);
    put(&mut b, tags + 3 * 16 + 12, 0x200);
    let h = META_FILE + 0x1100;
    b[h + 5] = 1; // Xbox ADPCM; rate 0 is 22.05 kHz and encoding 0 is mono
    b[h + 10] = 1; // one pitch range, the first
    b[h + 0xe..h + 0x10].copy_from_slice(&u16::MAX.to_le_bytes()); // no extra info
    put(&mut b, h + 0x10, 1741);
    let g = META_FILE + 0x1200;
    let base = META + 0x1200;
    for (idx, at) in [(4usize, 0x58u32), (5, 0x64), (8, 0x74)] {
        put(&mut b, g + idx * 8, 1);
        put(&mut b, g + idx * 8 + 4, base + at);
    }
    b[g + 0x58 + 10] = 1; // the range has one permutation
    put(&mut b, g + 0x64 + 8, SIZE);
    b[g + 0x64 + 14] = 1; // the permutation has one chunk
    put(&mut b, g + 0x74, DATA_AT as u32);
    put(&mut b, g + 0x74 + 4, SIZE);
    put(&mut b, g + 0x74 + 8, u32::MAX);
    for k in 0..BLOCKS {
        let at = DATA_AT + k * 36;
        b[at..at + 2].copy_from_slice(&((k as i16) * 10).to_le_bytes());
    }
    b
}

/// [`sound_map`] as a line somebody says that came without a mouth.
pub(crate) fn line_map() -> Vec<u8> {
    let mut b = sound_map();
    b[META_FILE + 0x1100 + 2] = 47; // mission_dialog
    b
}

/// [`sound_map`] with import names: the range is `default`, its
/// permutation `fire:1`.
pub(crate) fn named_sound_map() -> Vec<u8> {
    let mut b = sound_map();
    // The string-ID table, where the fixture's other maps have theirs.
    let (offsets, data) = (0xc00, 0xc40);
    let texts = b"\0default\0fire:1\0";
    b[data..data + texts.len()].copy_from_slice(texts);
    for (i, at) in [0u32, 1, 9].into_iter().enumerate() {
        put(&mut b, offsets + i * 4, at);
    }
    for (at, v) in [(0x164, 3), (0x168, texts.len() as u32), (0x16c, offsets as u32), (0x170, data as u32)] {
        put(&mut b, at, v);
    }
    let g = META_FILE + 0x1200;
    put(&mut b, g + 2 * 8, 2);
    put(&mut b, g + 2 * 8 + 4, META + 0x1200 + 0x80);
    put(&mut b, g + 0x80, 0x0700_0001);
    put(&mut b, g + 0x84, 0x0600_0002);
    b[g + 0x64] = 1; // the permutation's name is the second
    b
}

#[test]
fn a_permutation_and_its_range_have_their_import_names() {
    let t = Temp::new("names");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, named_sound_map(), tag_tests::registry());
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::SOUND_READ, json!({"tag": SND}));
    assert_eq!(v["ranges"][0]["name"], "default", "{v}");
    assert_eq!(v["ranges"][0]["permutations"][0]["name"], "fire:1");
}

/// The ticks of permutation 0's mouth curve, rising from 0 to 255 over the
/// sound's 1,741 ms (52 ticks at 30 Hz).
const CURVE: usize = 52;
/// Where the extra-info resource sits in the map's raw data: past the
/// sound's chunk (0x3300 + 600 blocks of 36 bytes ends at 0x8760).
const RESOURCE_AT: usize = 0x8800;

/// The sound map with two permutations and one extra info: permutation 0
/// is voiced (a 52-tick curve), permutation 1 unvoiced (a zero-length
/// entry). Everything is invented, in the retail extra-info layout. The
/// permutations block grows to two elements, so the chunk moves from
/// `+0x74` to `+0x90` and the extra info follows it.
pub(crate) fn mouth_map() -> Vec<u8> {
    let mut b = sound_map();
    let h = META_FILE + 0x1100;
    b[h + 0xe..h + 0x10].copy_from_slice(&0u16.to_le_bytes()); // the extra-info index
    let g = META_FILE + 0x1200;
    let base = META + 0x1200;
    b[g + 0x58 + 10] = 2; // the range has two permutations
    put(&mut b, g + 5 * 8, 2); // the permutations block has two elements
    // The chunks block moves out from under the second permutation.
    put(&mut b, g + 8 * 8 + 4, base + 0x90);
    put(&mut b, g + 0x90, DATA_AT as u32);
    put(&mut b, g + 0x90 + 4, SIZE);
    put(&mut b, g + 0x90 + 8, u32::MAX);
    // The range's second permutation: no chunks, no bytes, unvoiced. Its gain
    // is where the size of the moved chunk was.
    b[g + 0x64 + 16 + 4] = 0;
    put(&mut b, g + 0x64 + 16 + 8, 0);
    b[g + 0x64 + 16 + 14] = 0;
    b[g + 0x64 + 5] = 0; // permutation 0's descriptor
    b[g + 0x64 + 16 + 5] = 1; // permutation 1's descriptor

    // The extra-info resource, laid out as the converter writes it.
    let curve: Vec<u8> = (0..CURVE).map(|i| (i * 255 / (CURVE - 1)) as u8).collect();
    let data_len = curve.len();
    let block_start = (4 + data_len).next_multiple_of(4) + 4;
    let descriptors = 2 * 16;
    let resource_size = block_start + descriptors;
    let mut raw = b"hklb".to_vec();
    for value in [resource_size as u32, data_len as u32, 0, 2, 0] {
        raw.extend_from_slice(&value.to_le_bytes());
    }
    raw.extend_from_slice(b"crsr");
    raw.extend_from_slice(&curve);
    raw.resize(24 + block_start - 4, 0);
    raw.extend_from_slice(b"crsr");
    // Descriptor 0: permutation 0's curve, at 0 for its length. Descriptor
    // 1: permutation 1's zero-length entry, at the end of the data.
    for (at, len) in [(0u32, data_len as u32), (data_len as u32, 0)] {
        raw.extend_from_slice(&at.to_le_bytes());
        raw.extend_from_slice(&len.to_le_bytes());
        raw.extend_from_slice(&[0; 8]); // no facial sequence
    }
    raw.extend_from_slice(b"fklb");
    b[RESOURCE_AT..RESOURCE_AT + raw.len()].copy_from_slice(&raw);

    // The gestalt's extra-info element and its locators.
    let extra_at = 0xa0;
    let locators_at = extra_at + 0x2c;
    put(&mut b, g + 10 * 8, 1);
    put(&mut b, g + 10 * 8 + 4, base + extra_at as u32);
    let e = g + extra_at;
    put(&mut b, e + 8, RESOURCE_AT as u32); // the resource pointer, local
    put(&mut b, e + 0xc, raw.len() as u32);
    put(&mut b, e + 0x10, 16);
    put(&mut b, e + 0x14, resource_size as u32);
    put(&mut b, e + 0x18, 2); // two locators
    put(&mut b, e + 0x1c, base + locators_at as u32);
    put(&mut b, e + 0x24, 0x0100_fff8);
    put(&mut b, e + 0x28, u32::MAX);
    let l = g + locators_at;
    b[l..l + 8].copy_from_slice(&[1, 2, 0, 0, 0, 0, 0xff, 0xff]);
    put(&mut b, l + 8, data_len as u32);
    put(&mut b, l + 0xc, 4);
    b[l + 16..l + 24].copy_from_slice(&[0, 2, 8, 0, 8, 0, 16, 0]);
    put(&mut b, l + 16 + 8, descriptors as u32);
    put(&mut b, l + 16 + 0xc, block_start as u32);
    b
}

/// How far the mouth of [`spoken_map`] runs behind its sound, in ticks.
pub(crate) const SPOKEN_LATE: usize = 11;

/// [`mouth_map`] with words in its audio, loud and quiet with uneven gaps,
/// and a curve that opens for them [`SPOKEN_LATE`] ticks after they are said.
pub(crate) fn spoken_map() -> Vec<u8> {
    let mut b = mouth_map();
    let mut loud = [0.0f32; CURVE];
    for (from, long, most) in [(2usize, 4usize, 0.9f32), (8, 3, 0.4), (13, 6, 0.7), (22, 3, 1.0), (28, 7, 0.5), (37, 3, 0.8)] {
        for n in 0..long {
            loud[from + n] = most * ((n as f32 + 0.5) / long as f32 * std::f32::consts::PI).sin();
        }
    }
    for k in 0..BLOCKS {
        // A block is 64 samples of 22.05 kHz, a tick a thirtieth.
        let tick = (k * 64 * 30 / 22_050).min(CURVE - 1);
        let at = DATA_AT + k * 36;
        b[at..at + 2].copy_from_slice(&((loud[tick] * 20_000.0) as i16).to_le_bytes());
    }
    // Past the resource's header and its first mark.
    let curve = RESOURCE_AT + 28;
    for tick in 0..CURVE {
        b[curve + tick] = tick.checked_sub(SPOKEN_LATE).map_or(0, |t| (loud[t] * 255.0) as u8);
    }
    b
}

/// [`spoken_map`] with a second sound that is the first by another name.
pub(crate) fn two_spoken_map() -> Vec<u8> {
    let mut b = spoken_map();
    let mut names = fixture::NAMES.to_vec();
    names.extend(b"objects\\test\\second\0");
    fixture::tag_names(&mut b, &names);
    let sound = (0x1100, 0x14);
    let [globals, level, ..] = fixture::PAYLOADS;
    fixture::tag_index(&mut b, &[*b"matg", *b"scnr", *b"snd!", *b"ugh!", *b"snd!"], &[globals, level, sound, (0x1200, 0x200), sound]);
    b
}

/// [`mouth_map`] with a biped, `objects\test\talker`, to say the line. It
/// has no model.
pub(crate) fn mouth_and_speaker_map() -> Vec<u8> {
    let mut b = mouth_map();
    let mut names = fixture::NAMES.to_vec();
    names.extend(b"objects\\test\\talker\0");
    fixture::tag_names(&mut b, &names);
    let [globals, level, ..] = fixture::PAYLOADS;
    fixture::tag_index(&mut b, &[*b"matg", *b"scnr", *b"snd!", *b"ugh!", *b"bipd"], &[globals, level, (0x1100, 0x14), (0x1200, 0x200), globals]);
    b
}

/// [`mouth_map`] as a line somebody says, its second take with the audio of
/// the first and still without a mouth.
pub(crate) fn half_voiced_map() -> Vec<u8> {
    let mut b = mouth_map();
    b[META_FILE + 0x1100 + 2] = 47; // mission_dialog
    let second = META_FILE + 0x1200 + 0x64 + 16;
    put(&mut b, second + 8, SIZE);
    b[second + 14] = 1; // one chunk, the first
    b
}

/// [`half_voiced_map`] with its mouths in the shared cache beside it, which
/// is `half_voiced_map` as `shared.map`.
pub(crate) fn shared_mouth_map() -> Vec<u8> {
    let mut b = half_voiced_map();
    let away = ::map::RawPointer { file: ::map::ResourceFile::Shared, offset: RESOURCE_AT as u32 };
    put(&mut b, META_FILE + 0x1200 + 0xa0 + 8, away.encode());
    b
}

fn open(t: &Temp) -> (crate::App, Api) {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, sound_map(), tag_tests::registry());
    app.audition.headless = true;
    (app, Api::new())
}

fn open_mouth(t: &Temp) -> (crate::App, Api) {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut crate::App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn code_of(r: Reply) -> i64 {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e.code,
    }
}

#[test]
fn the_methods_are_listed() {
    let t = Temp::new("list");
    let (mut app, mut api) = open(&t);
    let list = call(&mut api, &mut app, m::METHODS, json!({}));
    for name in [m::SOUND_READ, m::SOUND_PLAY, m::SOUND_STOP, m::SOUND_MOUTH] {
        let row = list
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not listed"));
        assert_eq!(row["status"], "ready");
    }
}

#[test]
fn sound_read_lists_the_permutations_and_the_waveform() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_READ,
        json!({"tag": SND, "bins": 16}),
    );
    assert_eq!(r["sample_rate"], 22050);
    assert_eq!(r["compression"], "XboxAdpcm");
    assert_eq!(r["max_play_time_ms"], 1741);
    assert_eq!(
        r["ranges"],
        json!([{"name": null, "permutations": [{"name": null, "encoded_bytes": SIZE, "chunks": 1, "gain_db": 0, "skip_fraction": 0.0}]}])
    );
    // The header up front: no flags, class 0, and no
    // playback row in the invented gestalt.
    assert_eq!((r["flags"].as_u64(), r["class"].as_u64()), (Some(0), Some(0)));
    assert!(r["fields"].is_null());
    let s = &r["selected"];
    assert_eq!(s["frames"], BLOCKS * 64);
    assert_eq!(
        (s["rate"].as_u64(), s["channels"].as_u64()),
        (Some(22050), Some(1))
    );
    assert_eq!(s["duration_ms"], (BLOCKS * 64 * 1000 / 22050) as u64);
    let peaks = s["peaks"].as_array().unwrap();
    assert_eq!(peaks.len(), 16);
    // Block k holds the constant k * 10: the peaks rise with the clip.
    assert_eq!(peaks[0][0], 0);
    assert_eq!(peaks[15][1], 5990);
    assert_eq!(r["playback"]["playing"], false);
    // Nothing played, no output opened.
    assert!(r["playback"]["output"].is_null());

    // A permutation that is not there is named, and bad bins refuse.
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_READ,
        json!({"tag": SND, "permutation": 4}),
    );
    assert!(
        r["selected"]["error"]
            .as_str()
            .unwrap()
            .contains("no permutation 4")
    );
    assert_eq!(
        code_of(api.call(&mut app, m::SOUND_READ, json!({"tag": SND, "bins": 0}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn sound_read_refuses_a_tag_that_is_not_a_sound() {
    let t = Temp::new("notsound");
    let (mut app, mut api) = open(&t);
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::SOUND_READ,
            json!({"tag": "ugh!:objects\\test\\kit"})
        )),
        code::REFUSED
    );
}

#[test]
fn sound_play_plays_to_the_headless_output_and_stops() {
    let t = Temp::new("play");
    let (mut app, mut api) = open(&t);
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_PLAY,
        json!({"tag": SND, "from_ms": 100}),
    );
    assert_eq!(r["playing"], true);
    assert_eq!(r["output"], "headless");
    assert_eq!(r["frames"], BLOCKS * 64);
    assert_eq!(r["from_ms"], 100);
    let r = call(&mut api, &mut app, m::SOUND_READ, json!({"tag": SND}));
    assert_eq!(r["playback"]["playing"], true);
    assert_eq!(r["playback"]["range"], 0);
    assert_eq!(r["playback"]["output"], "headless");
    assert!(r["playback"]["position_ms"].as_u64().unwrap() >= 100);
    let r = call(&mut api, &mut app, m::SOUND_STOP, json!({}));
    assert_eq!(r["stopped"], true);
    let r = call(&mut api, &mut app, m::SOUND_STOP, json!({}));
    assert_eq!(r["stopped"], false);
}

#[test]
fn sound_mouth_reads_one_curve_and_one_null() {
    let t = Temp::new("mouth");
    let (mut app, mut api) = open_mouth(&t);
    // Permutation 0 is voiced: 52 ticks at 30 Hz, rising 0 to 1.
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(r["ticks"], CURVE);
    let curve = r["curve"].as_array().unwrap();
    assert_eq!(curve.len(), CURVE);
    assert_eq!(curve[0], 0.0);
    assert_eq!(curve[CURVE - 1], 1.0);
    // Permutation 1 is unvoiced: a zero-length mouth entry.
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_MOUTH,
        json!({"tag": SND, "permutation": 1}),
    );
    assert_eq!(r["ticks"], 0);
    assert!(r["curve"].is_null());
    // sound.read carries the same mouth on its selected permutation.
    let r = call(&mut api, &mut app, m::SOUND_READ, json!({"tag": SND}));
    assert_eq!(r["selected"]["mouth"]["ticks"], CURVE);
    assert_eq!(r["selected"]["mouth"]["curve"][0], 0.0);
    assert_eq!(r["selected"]["mouth"]["curve"][CURVE - 1], 1.0);
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_READ,
        json!({"tag": SND, "permutation": 1}),
    );
    assert!(r["selected"]["mouth"]["curve"].is_null());
    // The curve is read even where the audio cannot be: the codec-stream
    // map, without the executable.
    if std::env::var_os("H2_XBE").is_none() {
        let t = Temp::new("mouth-wma");
        let mut b = mouth_map();
        b[META_FILE + 0x1100 + 4] = 2; // encoding: codec
        let (mut app, ..) = tag_tests::app_with_registry(&t.0, b, tag_tests::registry());
        let mut api = Api::new();
        let r = call(&mut api, &mut app, m::SOUND_READ, json!({"tag": SND}));
        assert_eq!(
            r["selected"]["refusal"],
            crate::app::audition::NEEDS_EXECUTABLE
        );
        assert_eq!(r["selected"]["mouth"]["ticks"], CURVE);
    }
}

#[test]
fn a_codec_stream_without_the_executable_is_refused_by_name() {
    // `H2_XBE` names an executable for any source: then there is one.
    if std::env::var_os("H2_XBE").is_some() {
        return;
    }
    let t = Temp::new("wma");
    let mut b = sound_map();
    b[META_FILE + 0x1100 + 4] = 2; // encoding: codec
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, b, tag_tests::registry());
    app.audition.headless = true;
    let mut api = Api::new();
    let r = call(&mut api, &mut app, m::SOUND_READ, json!({"tag": SND}));
    assert_eq!(
        r["selected"]["refusal"],
        crate::app::audition::NEEDS_EXECUTABLE
    );
    assert_eq!(
        code_of(api.call(&mut app, m::SOUND_PLAY, json!({"tag": SND}))),
        code::REFUSED
    );
}

/// The differing bytes of two equal-length files, as `(offset, length)` runs.
fn runs(a: &[u8], b: &[u8]) -> Vec<(usize, usize)> {
    assert_eq!(a.len(), b.len());
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in (0..a.len()).filter(|&i| a[i] != b[i]) {
        match out.last_mut() {
            Some((s, n)) if *s + *n == i => *n += 1,
            _ => out.push((i, 1)),
        }
    }
    out
}

fn save_as(api: &mut Api, app: &mut crate::App, t: &Temp, name: &str) -> Vec<u8> {
    let out = t.0.join(name);
    let saved = call(
        api,
        app,
        m::DOC_SAVE_AS,
        json!({"doc": "map", "path": out.display().to_string()}),
    );
    assert_eq!(saved["saved"], true);
    std::fs::read(&out).unwrap()
}

#[test]
fn a_redrawn_curve_saves_as_its_bytes_and_the_checksum_only() {
    let t = Temp::new("mouth-write");
    let (mut app, mut api) = open_mouth(&t);
    let clean = save_as(&mut api, &mut app, &t, "clean.map");
    // Permutation 0's curve rose 0 to 255; draw it all open.
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_MOUTH,
        json!({"tag": SND, "curve": vec![1.0; CURVE]}),
    );
    assert_eq!(r["written"], json!({"ticks": CURVE, "changed": CURVE - 1, "edited": true}));
    assert_eq!(r["edited"], true);
    assert!(r["curve"].as_array().unwrap().iter().all(|v| *v == 1.0));
    // Every read shows it before the save.
    let r = call(&mut api, &mut app, m::SOUND_READ, json!({"tag": SND}));
    assert_eq!(r["selected"]["mouth"]["curve"][0], 1.0);
    let edited = save_as(&mut api, &mut app, &t, "edited.map");
    let curve_at = RESOURCE_AT + 0x1c;
    for (at, len) in runs(&clean, &edited) {
        // The curve's bytes, or the header (its checksum).
        assert!(
            (at >= curve_at && at + len <= curve_at + CURVE) || at + len <= 0x800,
            "a change at {at:#x} for {len}"
        );
    }
    assert!(edited[curve_at..curve_at + CURVE].iter().all(|&b| 255 == b));
    assert_eq!(edited.len(), clean.len());
    // Undo: the file's curve is back, and the save is the clean one.
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"undo": true}));
    assert_eq!(r["undone"]["permutation"], 0);
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(r["curve"][0], 0.0);
    assert_eq!(r["edited"], false);
    assert_eq!(save_as(&mut api, &mut app, &t, "undone.map"), clean);
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"undo": true}));
    assert!(r["undone"].is_null());
}

#[test]
fn a_curve_drawn_back_to_the_files_is_not_an_edit_and_revert_gives_the_files() {
    let t = Temp::new("mouth-revert");
    let (mut app, mut api) = open_mouth(&t);
    let stored = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}))["curve"].clone();
    call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND, "curve": vec![0.5; CURVE]}));
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND, "revert": true}));
    assert_eq!((r["edited"].clone(), r["curve"].clone()), (json!(false), stored.clone()));
    // Undo takes the revert back: the half-open curve is again drawn.
    call(&mut api, &mut app, m::SOUND_MOUTH, json!({"undo": true}));
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(r["edited"], true);
    // Drawing the stored values is no edit.
    call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND, "curve": stored}));
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(r["edited"], false);
}

#[test]
fn an_unvoiced_permutation_another_length_and_bad_params_are_refused() {
    let t = Temp::new("mouth-refuse");
    let (mut app, mut api) = open_mouth(&t);
    let refused = |api: &mut Api, app: &mut crate::App, p: Value| match api.call(app, m::SOUND_MOUTH, p) {
        Ok(v) => panic!("expected a refusal, got {v}"),
        Err(e) => (e.code, e.message),
    };
    // Permutation 1 has no curve, and the game moves no mouth to a sound of
    // its class.
    let (c, why) = refused(
        &mut api,
        &mut app,
        json!({"tag": SND, "permutation": 1, "curve": [0.5]}),
    );
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("projectile_impact") && why.contains("mission_dialog"), "{why}");
    let (c, why) = refused(&mut api, &mut app, json!({"tag": SND, "curve": vec![0.5; 3]}));
    assert_eq!(c, code::REFUSED);
    assert!(why.contains("52 ticks and 3 were given"), "{why}");
    let (c, _) = refused(&mut api, &mut app, json!({"tag": SND, "curve": [1.5]}));
    assert_eq!(c, code::INVALID_PARAMS);
    let (c, _) = refused(
        &mut api,
        &mut app,
        json!({"tag": SND, "curve": vec![0.5; CURVE], "revert": true}),
    );
    assert_eq!(c, code::INVALID_PARAMS);
    let (c, _) = refused(
        &mut api,
        &mut app,
        json!({"tag": SND, "from_sound": {"gain": 9}}),
    );
    assert_eq!(c, code::INVALID_PARAMS);
    // Nothing was written by any of them.
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!(r["edited"], false);
}

/// A take that came without a mouth is given one beside the other's, as long
/// as its sound; nothing in the map changes.
#[test]
fn a_permutation_without_a_curve_is_given_one() {
    let t = Temp::new("mouth-give");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, half_voiced_map(), tag_tests::registry());
    app.audition.headless = true;
    let mut api = Api::new();
    let second = |extra: Value| {
        let mut p = json!({"tag": SND, "permutation": 1});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p
    };
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, second(json!({})));
    assert!(r["curve"].is_null(), "{r}");
    // 38,400 frames at 22.05 kHz are 52.2 ticks.
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, second(json!({"from_sound": {}})));
    assert_eq!((r["ticks"].clone(), r["edited"].clone()), (json!(53), json!(true)));
    let r = call(&mut api, &mut app, m::SOUND_READ, second(json!({})));
    assert_eq!(r["selected"]["mouth"]["ticks"], 53);
    assert!(!app.session.is_dirty(), "the map is as it was");
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, json!({"tag": SND}));
    assert_eq!((r["ticks"].clone(), r["edited"].clone()), (json!(CURVE), json!(false)), "the other take's stays");
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, second(json!({"revert": true})));
    assert!(r["curve"].is_null() && r["edited"] == false, "{r}");
    call(&mut api, &mut app, m::SOUND_MOUTH, json!({"undo": true}));
    let r = call(&mut api, &mut app, m::SOUND_MOUTH, second(json!({})));
    assert_eq!(r["edited"], true);
}

#[test]
fn from_the_sound_fills_the_curve_from_the_loudness() {
    let t = Temp::new("mouth-from");
    let (mut app, mut api) = open_mouth(&t);
    let r = call(
        &mut api,
        &mut app,
        m::SOUND_MOUTH,
        json!({"tag": SND, "from_sound": {"gain": 1.0, "smoothing": 0.0}}),
    );
    assert_eq!(r["ticks"], CURVE);
    assert_eq!(r["edited"], true);
    let curve = r["curve"].as_array().unwrap();
    // The invented audio gets louder to the end: the last tick is the
    // loudest, so it is fully open, and the first is nearly closed.
    assert_eq!(curve[CURVE - 1], 1.0);
    assert!(curve[0].as_f64().unwrap() < 0.5);
}
