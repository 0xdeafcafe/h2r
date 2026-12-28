//! `lsnd.*` over the sound map with an invented looping sound added as a
//! fifth tag: one track whose in and loop are the invented `snd!` (no game
//! data).
use std::path::{Path, PathBuf};

use map::FourCC;
use scenario_edit::fixture::{INDEX, META, META_FILE, id, put};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::api::Api;
use crate::app::tag_tests;

pub(crate) const LSND: &str = r"lsnd:sound\music\test_loop";
/// Where the looping sound's payload is, in the metadata.
const LSND_AT: usize = 0x1500;
/// The invented sound's length: 38,400 frames at 22.05 kHz.
const PIECE_MS: f64 = 1741.0;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-lsnd-{tag}-{}", std::process::id()));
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

/// The sound map ([`crate::api::sound::tests::sound_map`]) with its tag
/// index and names written again for five tags, the fifth a looping sound.
pub(crate) fn music_map() -> Vec<u8> {
    let mut b = crate::api::sound::tests::sound_map();
    let names: &[u8] =
        b"globals\0levels\\test\\fixture\0objects\\test\\blaster\0objects\\test\\kit\0sound\\music\\test_loop\0";
    let count = names.iter().filter(|&&c| c == 0).count();
    b[0x980..0x980 + names.len()].copy_from_slice(names);
    put(&mut b, 0x2c0, count as u32);
    put(&mut b, 0x2c4, 0x980);
    put(&mut b, 0x2c8, names.len() as u32);
    put(&mut b, 0x2cc, 0x900);
    let mut at = 0;
    for (i, n) in names.split(|&c| c == 0).take(count).enumerate() {
        put(&mut b, 0x900 + i * 4, at);
        at += n.len() as u32 + 1;
    }
    let classes = [*b"matg", *b"scnr", *b"snd!", *b"ugh!", *b"lsnd"];
    let payloads = [(0usize, 0x10usize), (0x100, 0x1000), (0x1100, 0x14), (0x1200, 0x200), (LSND_AT, 0x100)];
    let groups = INDEX + 32;
    let tags = groups + classes.len() * 12;
    for (i, c) in classes.iter().enumerate() {
        put(&mut b, groups + i * 12, FourCC(*c).as_u32());
        put(&mut b, groups + i * 12 + 4, u32::MAX);
        put(&mut b, groups + i * 12 + 8, u32::MAX);
        let t = tags + i * 16;
        put(&mut b, t, FourCC(*c).as_u32());
        put(&mut b, t + 4, id(i as u32).0);
        put(&mut b, t + 8, META + payloads[i].0 as u32);
        put(&mut b, t + 12, payloads[i].1 as u32);
    }
    for (o, v) in [
        (0, 0x8000_0020),
        (4, classes.len() as u32),
        (8, 0x8000_0020 + 12 * classes.len() as u32),
        (12, id(1).0),
        (16, id(0).0),
        (24, classes.len() as u32),
        (28, FourCC(*b"tags").as_u32()),
    ] {
        put(&mut b, INDEX + o, v);
    }
    // The looping sound: one track at +0x40, no detail sounds.
    let l = META_FILE + LSND_AT;
    b[l..l + 0x100].fill(0);
    put(&mut b, l + 0x1c, 1);
    put(&mut b, l + 0x20, META + LSND_AT as u32 + 0x40);
    let t = l + 0x40;
    put(&mut b, t + 0x10, 0.5f32.to_bits()); // fade out, seconds
    for piece in crate::app::music::PIECES {
        put(&mut b, t + piece.offset as usize, u32::MAX);
        put(&mut b, t + piece.offset as usize + 4, u32::MAX);
    }
    for offset in [0x14, 0x1c] {
        put(&mut b, t + offset, FourCC(*b"snd!").as_u32());
        put(&mut b, t + offset + 4, id(2).0);
    }
    b
}

fn open(t: &Temp) -> (crate::App, Api) {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, music_map(), tags::registry::Registry::builtin());
    app.audition.headless = true;
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut crate::App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

/// A 16-bit mono WAV of `ms` at 22.05 kHz, a quiet ramp.
pub(crate) fn wav(path: &Path, ms: u32) {
    let frames = 22050 * ms as usize / 1000;
    let w = sound_edit::Wave {
        channels: 1,
        rate: 22050,
        pcm: (0..frames).map(|i| (i % 2000) as i16).collect(),
    };
    std::fs::write(path, w.to_wav()).unwrap();
}

fn pieces(r: &Value) -> Vec<(String, Value, Value)> {
    r["tracks"][0]["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["piece"].as_str().unwrap().to_owned(), p["source"].clone(), p["length_ms"].clone()))
        .collect()
}

#[test]
fn lsnd_read_times_the_decoded_pieces_and_lays_out_the_engines_chain() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LSND_READ, json!({"tag": LSND, "stop_at_ms": 5000}));
    assert_eq!(r["tracks"].as_array().unwrap().len(), 1);
    let p = pieces(&r);
    assert_eq!(p[0], ("in".to_owned(), json!("decoded"), json!(PIECE_MS)));
    assert_eq!(p[1], ("loop".to_owned(), json!("decoded"), json!(PIECE_MS)));
    assert_eq!(p[2], ("out".to_owned(), Value::Null, Value::Null));
    assert_eq!(r["tracks"][0]["pieces"][0]["sound"], r"objects\test\blaster");
    assert_eq!(r["tracks"][0]["fade_out"], 0.5);
    // In, then the loop until the stop, which fades it over 0.5 s; no out.
    let spans: Vec<(String, f64)> = r["spans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["piece"].as_str().unwrap().to_owned(), s["start_ms"].as_f64().unwrap()))
        .collect();
    assert_eq!(
        spans,
        [("in".to_owned(), 0.0), ("loop".to_owned(), PIECE_MS), ("loop".to_owned(), 2.0 * PIECE_MS)]
    );
    assert_eq!(r["spans"][2]["fade"], json!([5000.0, 500.0]));
    // The faded loop ends with its sound, before its fade would.
    assert_eq!(r["length_ms"], 3.0 * PIECE_MS);
    // A tag that is not a looping sound is refused by name.
    let e = api.call(&mut app, m::LSND_READ, json!({"tag": r"snd!:objects\test\blaster"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("not a looping sound"), "{}", e.message);
}

#[test]
fn lsnd_set_writes_a_track_field_and_a_piece_as_undoable_tag_edits() {
    let t = Temp::new("set");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LSND_SET, json!({"tag": LSND, "track": 0, "field": "gain", "value": -3}));
    assert_eq!(r["tracks"][0]["gain_db"], -3.0);
    let r = call(&mut api, &mut app, m::LSND_SET, json!({"tag": LSND, "track": 0, "field": "in", "value": null}));
    assert!(r["tracks"][0]["pieces"][0]["sound"].is_null());
    // Without its in, the track starts on its loop.
    assert_eq!(r["spans"][0]["piece"], "loop");
    let r = call(
        &mut api,
        &mut app,
        m::LSND_SET,
        json!({"tag": LSND, "track": 0, "field": "alt_loop", "value": r"objects\test\blaster"}),
    );
    assert_eq!(r["tracks"][0]["pieces"][4]["sound"], r"objects\test\blaster");
    for bad in [
        json!({"tag": LSND, "track": 0, "field": "volume", "value": 1}),
        json!({"tag": LSND, "track": 3, "field": "gain", "value": 1}),
        json!({"tag": LSND, "track": 0, "field": "loop", "value": r"objects\test\nothing"}),
    ] {
        assert_eq!(api.call(&mut app, m::LSND_SET, bad).unwrap_err().code, code::INVALID_PARAMS);
    }
}

#[test]
fn a_swap_times_the_piece_by_its_file_and_saves_as_a_raw_patch_and_sidecar() {
    let t = Temp::new("swap");
    let (mut app, mut api) = open(&t);
    let file = t.0.join("beat.wav");
    wav(&file, 2000);
    let r = call(
        &mut api,
        &mut app,
        m::LSND_SET,
        json!({"tag": LSND, "swap": {"track": 0, "piece": "loop", "file": file.display().to_string(), "crossfade_ms": 200}}),
    );
    let loop_piece = &r["tracks"][0]["pieces"][1];
    assert_eq!(loop_piece["source"], "swap");
    // The crossfade folds 200 ms of the tail over the head.
    assert_eq!(loop_piece["length_ms"], 1800.0);
    assert_eq!(loop_piece["swap"]["crossfade_ms"], 200.0);
    let saved = call(&mut api, &mut app, m::LSND_SAVE, json!({"tag": LSND}));
    let files: Vec<&str> = saved["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    assert_eq!(files, [r"sources/music/test_loop/track0-loop.wav", r"sources/music/test_loop/track0-loop.sound.yaml"]);
    assert_eq!(saved["patches"].as_array().unwrap().len(), 1);
    let dir = crate::app::sound_import::package_dir(&app.data_root(), saved["package"].as_str().unwrap()).unwrap();
    let sidecar = std::fs::read_to_string(dir.join(files[1])).unwrap();
    assert!(sidecar.contains("replace: true"), "{sidecar}");
    assert!(sidecar.contains("loop_crossfade"), "{sidecar}");
    // A second save replaces the first's patch.
    let again = call(&mut api, &mut app, m::LSND_SAVE, json!({"tag": LSND}));
    assert_eq!(again["patches"].as_array().unwrap().len(), 1);
    assert_eq!(again["patches"], saved["patches"], "it is the same patch");

    // Another piece in its place is an entry, and the first comes back.
    let package = saved["package"].as_str().unwrap();
    let first = std::fs::read(dir.join(files[0])).unwrap();
    wav(&file, 1000);
    call(
        &mut api,
        &mut app,
        m::LSND_SET,
        json!({"tag": LSND, "swap": {"track": 0, "piece": "loop", "file": file.display().to_string()}}),
    );
    call(&mut api, &mut app, m::LSND_SAVE, json!({"tag": LSND}));
    assert_ne!(std::fs::read(dir.join(files[0])).unwrap(), first);
    let last = app.change_list(package).unwrap().pop().unwrap();
    app.change_revert(package, &last.id).unwrap();
    assert_eq!(std::fs::read(dir.join(files[0])).unwrap(), first);

    // Unswapped, the loop is the map's sound again.
    let r = call(&mut api, &mut app, m::LSND_SET, json!({"tag": LSND, "unswap": {"track": 0, "piece": "loop"}}));
    assert_eq!(r["tracks"][0]["pieces"][1]["source"], "decoded");
}

#[test]
fn lsnd_play_mixes_to_the_headless_output_with_mute() {
    let t = Temp::new("play");
    let (mut app, mut api) = open(&t);
    let r = call(&mut api, &mut app, m::LSND_PLAY, json!({"tag": LSND, "stop_at_ms": 3000}));
    assert_eq!(r["playing"], true);
    assert_eq!(r["output"], "headless");
    assert_eq!(r["sounds"], 2);
    assert!(r["silent"].as_array().unwrap().is_empty());
    assert!((r["length_ms"].as_f64().unwrap() - 2.0 * PIECE_MS).abs() < 1.0);
    let r = call(&mut api, &mut app, m::LSND_SET, json!({"tag": LSND, "mute": [true]}));
    assert_eq!(r["tracks"][0]["muted"], true);
    call(&mut api, &mut app, m::SOUND_STOP, json!({}));
}
