//! SN2 (docs/apps/studio/studio-redesign.md): a `sound` item with a `tag` builds
//! to a `snd!` and rows of the map's gestalt. The clips are invented
//! sines made here; no disc bytes.
use audio::adpcm;
use tag_writers::sounds::gestalt::{Chunk, ChunkPointer, SoundGestalt, UGH, blocks};
use map::FourCC;
use map::build::{TagPayload, TagSet};
use tags::repo::TagKey;
use tags::sound::{Compression, Encoding, SampleRate, SoundHeader};

use super::*;
use crate::import::{Clip, class_of, encode};
use crate::tests::{base, pkg, target};

const SND: FourCC = FourCC(*b"snd!");

/// `frames` frames of sines: 440 Hz on the left, 660 Hz at half the
/// amplitude on the right (stereo).
pub(crate) fn sines(channels: u16, rate: u32, frames: usize) -> Clip {
    let tone = |hz: f32, amp: f32, i: usize| {
        ((i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * amp) as i16
    };
    let mut pcm = Vec::new();
    for i in 0..frames {
        pcm.push(tone(440.0, 12000.0, i));
        if channels == 2 {
            pcm.push(tone(660.0, 6000.0, i));
        }
    }
    Clip {
        channels,
        rate,
        pcm,
    }
}

/// The 16-bit PCM WAV file of `clip`.
pub(crate) fn wav_of(clip: &Clip) -> Vec<u8> {
    let data = clip.pcm.len() as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(clip.channels.to_le_bytes());
    b.extend(clip.rate.to_le_bytes());
    b.extend((clip.rate * u32::from(clip.channels) * 2).to_le_bytes());
    b.extend((clip.channels * 2).to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for s in &clip.pcm {
        b.extend(s.to_le_bytes());
    }
    b
}

/// A package of sound items: (file, tag, the file's bytes).
fn sounds(id: &str, items: &[(&str, &str, &[u8])]) -> Loaded {
    let list: Vec<(&str, &str, Option<&str>, &str)> = items
        .iter()
        .map(|(f, t, _)| ("sound", *f, Some(*t), "all"))
        .collect();
    let files: Vec<(&str, &[u8])> = items.iter().map(|(f, _, b)| (*f, *b)).collect();
    pkg(id, &[], &list, &files)
}

/// `base` with a gestalt of invented rows: a playback, a pitch range, a
/// permutation and a chunk of a file the set does not hold.
fn base_with_gestalt() -> TagSet {
    let mut set = base();
    let mut g = SoundGestalt::default();
    g.push(blocks::PLAYBACKS, &[7; 0x38], false);
    g.push(blocks::PITCH_RANGES, &[9; 12], false);
    g.push(blocks::PERMUTATIONS, &[5; 16], false);
    g.chunks.push(Chunk {
        pointer: ChunkPointer::Stored(0x8000_0010),
        size: 0x20,
        runtime: u32::MAX,
    });
    g.install(&mut set, "invented\\gestalt").unwrap();
    set
}

fn header_of(set: &TagSet, path: &str) -> SoundHeader {
    let id = set.find(SND, path).expect("the snd! is in the map");
    let TagPayload::Built(b) = &set.tag(id).unwrap().payload else {
        panic!("not built");
    };
    SoundHeader::decode(&b.bytes).unwrap()
}

/// The ADPCM bytes of permutation `n` of the set's gestalt, from its
/// chunks' raw resources.
fn adpcm_of(set: &TagSet, g: &SoundGestalt, n: usize) -> Vec<u8> {
    let p = &g.flat[blocks::PERMUTATIONS][n * 16..n * 16 + 16];
    let (first, count) = (
        u16::from_le_bytes([p[12], p[13]]) as usize,
        u16::from_le_bytes([p[14], p[15]]) as usize,
    );
    let mut out = Vec::new();
    for c in &g.chunks[first..first + count] {
        let ChunkPointer::Local(r) = c.pointer else {
            panic!("a chunk this build did not add");
        };
        assert_eq!(set.raw[r.0].bytes.len() as u32, c.size);
        out.extend(&set.raw[r.0].bytes);
    }
    out
}

#[test]
fn an_invented_wav_builds_to_a_snd_that_decodes_to_the_same_samples() {
    let clip = sines(1, 22_050, 1000);
    let wav = wav_of(&clip);
    let pkg = sounds("s", &[("a.wav", "invented\\snd\\a", wav.as_slice())]);
    assert_eq!(check_package(&pkg), vec![]);
    let mut set = base();
    let report = build(&mut set, &[pkg], &target(), None).unwrap();
    assert_eq!(
        report.added,
        vec![
            TagKey::new(SND, "invented\\snd\\a"),
            TagKey::new(UGH, tag_writers::sounds::gestalt::DEFAULT_NAME),
        ]
    );
    assert!(report.changed.is_empty());

    let h = header_of(&set, "invented\\snd\\a");
    assert_eq!(h.sample_rate, SampleRate::Hz22050);
    assert_eq!(h.encoding, Encoding::Mono);
    assert_eq!(h.compression, Compression::XboxAdpcm);
    assert_eq!((h.first_pitch_range, h.pitch_range_count), (0, 1));
    assert_eq!(h.class, 51);
    assert_eq!(h.extra_info, 0xffff);
    assert_eq!(h.max_play_time, 1000 * 1000 / 22_050);

    let g = SoundGestalt::from_set(&set).unwrap();
    assert_eq!(g.count(blocks::PITCH_RANGES), 1);
    assert_eq!(g.count(blocks::PERMUTATIONS), 1);
    assert_eq!(g.chunks.len(), 1);
    let bytes = adpcm_of(&set, &g, 0);
    // 1000 frames are 16 blocks of 64.
    assert_eq!(bytes.len(), 16 * 36);
    let perm = &g.flat[blocks::PERMUTATIONS];
    assert_eq!(
        u32::from_le_bytes(perm[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
    let back = adpcm::decode(&bytes, 1).unwrap();
    assert_eq!(back.len(), 1024);
    for (i, (&a, &b)) in clip.pcm.iter().zip(&back).enumerate().skip(16) {
        assert!((i32::from(a) - i32::from(b)).abs() <= 1500, "frame {i}: {a} vs {b}");
    }
}

#[test]
fn a_sound_joins_the_gestalt_and_keeps_the_rows_already_in_it() {
    let (a, b) = (sines(1, 22_050, 300), sines(2, 44_100, 700));
    let (wa, wb) = (wav_of(&a), wav_of(&b));
    let pkg = sounds(
        "s",
        &[
            ("a.wav", "invented\\snd\\a", wa.as_slice()),
            ("b.wav", "invented\\snd\\b", wb.as_slice()),
        ],
    );
    let mut set = base_with_gestalt();
    let report = build(&mut set, &[pkg], &target(), None).unwrap();
    // The gestalt is a tag of the base, changed, not one added.
    assert_eq!(
        report.added,
        vec![
            TagKey::new(SND, "invented\\snd\\a"),
            TagKey::new(SND, "invented\\snd\\b"),
        ]
    );
    assert_eq!(
        report.changed.iter().cloned().collect::<Vec<_>>(),
        vec![TagKey::new(UGH, "invented\\gestalt")]
    );

    let g = SoundGestalt::from_set(&set).unwrap();
    // The rows that were there.
    assert_eq!(g.element(blocks::PLAYBACKS, 0), &[7; 0x38]);
    assert_eq!(g.element(blocks::PITCH_RANGES, 0), &[9; 12]);
    assert_eq!(g.element(blocks::PERMUTATIONS, 0), &[5; 16]);
    assert_eq!(g.chunks[0].pointer, ChunkPointer::Stored(0x8000_0010));
    assert_eq!(g.chunks[0].size, 0x20);
    // And the new ones after them: the two sounds' playback is one row.
    assert_eq!(g.count(blocks::PLAYBACKS), 2);
    assert_eq!(g.count(blocks::PITCH_RANGES), 3);
    assert_eq!(g.count(blocks::PERMUTATIONS), 3);
    assert_eq!(g.chunks.len(), 3);
    let (ha, hb) = (
        header_of(&set, "invented\\snd\\a"),
        header_of(&set, "invented\\snd\\b"),
    );
    assert_eq!((ha.first_pitch_range, hb.first_pitch_range), (1, 2));
    assert_eq!(hb.sample_rate, SampleRate::Hz44100);
    assert_eq!(hb.encoding, Encoding::Stereo);
    // Each sound's own samples are its own chunk.
    assert_eq!(adpcm_of(&set, &g, 1).len(), 5 * 36);
    assert_eq!(adpcm_of(&set, &g, 2).len(), 11 * 72);
}

#[test]
fn a_long_sound_is_cut_into_chunks_that_add_up() {
    // 2067 blocks of 64 frames at 44.1 kHz: 74,412 bytes.
    let clip = sines(1, 44_100, 2067 * 64);
    let wav = wav_of(&clip);
    let mut set = base();
    build(
        &mut set,
        &[sounds("s", &[("a.wav", "invented\\snd\\long", wav.as_slice())])],
        &target(),
        None,
    )
    .unwrap();
    let g = SoundGestalt::from_set(&set).unwrap();
    assert_eq!(g.chunks.len(), 3);
    assert!(g.chunks.iter().all(|c| c.size as usize <= tag_writers::sounds::convert::CHUNK_LEN));
    assert_eq!(g.chunks.iter().map(|c| c.size as usize).sum::<usize>(), 2067 * 36);
    // A chunk is whole blocks, so a stream can be cut anywhere between them.
    assert!(g.chunks.iter().all(|c| c.size % 36 == 0));
    assert_eq!(header_of(&set, "invented\\snd\\long").max_play_time, 2067 * 64 * 1000 / 44_100);
    let whole = adpcm_of(&set, &g, 0);
    assert_eq!(adpcm::decode(&whole, 1).unwrap().len(), 2067 * 64);
}

#[test]
fn a_clip_is_resampled_to_a_rate_the_format_names() {
    assert_eq!(import::target_rate(8_000), (0, 22_050));
    assert_eq!(import::target_rate(22_050), (0, 22_050));
    assert_eq!(import::target_rate(24_000), (2, 32_000));
    assert_eq!(import::target_rate(44_100), (1, 44_100));
    assert_eq!(import::target_rate(48_000), (1, 44_100));

    let e = encode(&sines(2, 48_000, 4800)).unwrap();
    assert_eq!((e.rate_code, e.rate, e.channels, e.frames), (1, 44_100, 2, 4410));
    // 4410 frames are 69 blocks of two channels.
    assert_eq!(e.adpcm.len(), 69 * 72);
    let back = adpcm::decode(&e.adpcm, 2).unwrap();
    assert_eq!(back.len(), 69 * 64 * 2);
    // The left tone keeps its level and the right stays at half of it.
    let peak = |ch: usize| {
        back.iter()
            .skip(ch)
            .step_by(2)
            .take(4000)
            .skip(200)
            .map(|v| i32::from(*v).abs())
            .max()
            .unwrap()
    };
    assert!((10_000..14_000).contains(&peak(0)), "{}", peak(0));
    assert!((4_000..8_000).contains(&peak(1)), "{}", peak(1));
}

#[test]
fn what_cannot_be_a_sound_is_refused_by_name() {
    // A tag the base has.
    let wav = wav_of(&sines(1, 22_050, 200));
    let taken = sounds("s", &[("a.wav", "invented\\snd\\boom", wav.as_slice())]);
    let err = build(&mut base(), &[taken], &target(), None).unwrap_err();
    assert!(err.why.contains("already in the map"), "{err}");
    // Two items on one path.
    let twice = sounds(
        "s",
        &[("a.wav", "invented\\snd\\a", wav.as_slice()), ("b.wav", "invented\\snd\\a", wav.as_slice())],
    );
    let err = build(&mut base(), &[twice], &target(), None).unwrap_err();
    assert!(err.why.contains("already added"), "{err}");
    // Not a WAV: the static check says so, before any map.
    let bad = sounds("s", &[("a.wav", "invented\\snd\\a", b"not a wav")]);
    assert!(check_package(&bad)[0].what.contains("RIFF"));
    assert!(encode(&Clip { channels: 3, rate: 22_050, pcm: vec![0; 30] }).is_err());
    assert!(encode(&Clip { channels: 1, rate: 22_050, pcm: Vec::new() }).is_err());
}

#[test]
fn a_sound_with_a_tag_changes_the_map_and_one_without_does_not() {
    let wav = wav_of(&sines(1, 22_050, 100));
    let tagged = sounds("s", &[("a.wav", "invented\\snd\\a", wav.as_slice())]);
    assert!(changes_map(&tagged.package.manifest.items[0]));
    let bare = pkg(
        "s",
        &[],
        &[("sound", "a.wav", None, "all")],
        &[("a.wav", wav.as_slice())],
    );
    assert!(!changes_map(&bare.package.manifest.items[0]));
    // The rewrite serves a map the tagged package changes.
    assert!(!PackageRewrite::new(vec![tagged]).is_empty());
    assert!(PackageRewrite::new(vec![bare]).is_empty());
}

#[test]
fn a_class_is_a_name_or_a_number() {
    assert_eq!(class_of("ui"), Ok(51));
    assert_eq!(class_of("Weapon_Fire"), Ok(4));
    assert_eq!(class_of("4"), Ok(4));
    assert!(class_of("3").is_err(), "3 is not a class");
    assert!(class_of("nope").unwrap_err().contains("weapon_fire"));
    assert_eq!(import::DEFAULT_CLASS_NAME, "ui");
    assert_eq!(class_of(import::DEFAULT_CLASS_NAME), Ok(import::DEFAULT_CLASS));
}

#[test]
fn a_sidecar_beside_the_wav_names_the_class() {
    let wav = wav_of(&sines(1, 22_050, 200));
    let with = |yaml: &'static str| {
        pkg(
            "s",
            &[],
            &[
                ("sound", "sounds/a.wav", Some("invented\\snd\\a"), "all"),
                ("data", "sounds/a.sound.yaml", None, "all"),
            ],
            &[
                ("sounds/a.wav", wav.as_slice()),
                ("sounds/a.sound.yaml", yaml.as_bytes()),
            ],
        )
    };
    assert_eq!(import::sidecar_path("sounds/a.wav"), "sounds/a.sound.yaml");
    assert_eq!(import::sidecar_path("a"), "a.sound.yaml");
    let mut set = base();
    build(&mut set, &[with("class: weapon_fire\n")], &target(), None).unwrap();
    assert_eq!(header_of(&set, "invented\\snd\\a").class, 4);
    // A class that is not one is refused by the static check, by name.
    let found = check_package(&with("class: nonsense\n"));
    assert!(found[0].what.contains("class"), "{found:?}");
    assert!(found[0].what.contains("nonsense"), "{found:?}");
}

#[test]
fn a_sidecars_edit_list_is_rendered_before_the_encode() {
    // 22,050 Hz: a 1000 ms clip trimmed to its first 500 ms is half the
    // frames, and the WAV in the package is the file it was.
    let wav = wav_of(&sines(1, 22_050, 22_050));
    let with = |yaml: &'static str| {
        pkg(
            "s",
            &[],
            &[
                ("sound", "sounds/a.wav", Some("invented\\snd\\a"), "all"),
                ("data", "sounds/a.sound.yaml", None, "all"),
            ],
            &[
                ("sounds/a.wav", wav.as_slice()),
                ("sounds/a.sound.yaml", yaml.as_bytes()),
            ],
        )
    };
    let whole = with("class: weapon_fire\n");
    let trimmed = with("edits:\n- op: trim\n  start_ms: 0\n  end_ms: 500\n- op: fade_out\n  ms: 100\n");
    assert_eq!(check_package(&trimmed), vec![]);
    let (mut a, mut b) = (base(), base());
    build(&mut a, &[whole], &target(), None).unwrap();
    build(&mut b, &[trimmed], &target(), None).unwrap();
    assert_eq!(header_of(&a, "invented\\snd\\a").max_play_time, 1000);
    assert_eq!(header_of(&b, "invented\\snd\\a").max_play_time, 500);
    // An edit that cannot apply is a named failure of the item.
    let bad = with("edits:\n- op: trim\n  start_ms: 5000\n");
    let found = check_package(&bad);
    assert!(found[0].what.contains("edit 0"), "{found:?}");
}

/// A sidecar's `replace: true`: the item writes over the base's `snd!` in
/// place. The tag keeps its datum, flags and class and copies its playback
/// row; the WAV and the sidecar's permutation are its two permutations, the
/// second with its gain and a mouth curve.
#[test]
fn a_replace_sidecar_writes_over_the_maps_sound_in_place() {
    let boom = "invented\\snd\\boom";
    let first = sines(1, 22_050, 640);
    let second = sines(2, 44_100, 900);
    let (w1, w2) = (wav_of(&first), wav_of(&second));
    let yaml = "replace: true\npermutations:\n  - file: sounds/b.wav\n    gain_db: -6\n    mouth: [0, 128, 255]\n";
    let pkg = pkg(
        "s",
        &[],
        &[
            ("sound", "sounds/a.wav", Some(boom), "all"),
            ("data", "sounds/a.sound.yaml", None, "all"),
            ("sound", "sounds/b.wav", None, "all"),
        ],
        &[
            ("sounds/a.wav", w1.as_slice()),
            ("sounds/a.sound.yaml", yaml.as_bytes()),
            ("sounds/b.wav", w2.as_slice()),
        ],
    );
    assert_eq!(check_package(&pkg), vec![]);
    let mut set = base_with_gestalt();
    let id = set.find(SND, boom).unwrap();
    if let Some(TagPayload::Built(b)) = set.tag_mut(id).map(|t| &mut t.payload) {
        b.bytes[0..2].copy_from_slice(&0x1c00u16.to_le_bytes());
        b.bytes[2] = 4;
    }
    let report = build(&mut set, &[pkg], &target(), None).unwrap();
    assert!(report.added.is_empty(), "{:?}", report.added);
    assert!(report.changed.contains(&TagKey::new(SND, boom)));
    assert_eq!(report.replaced.len(), 1);
    assert_eq!(set.find(SND, boom), Some(id), "the sound keeps its datum");

    let h = header_of(&set, boom);
    assert_eq!((h.flags, h.class), (0x1c00, 4), "flags and class are kept");
    // One rate and channel count for both: the faster part's, stereo.
    assert_eq!(h.sample_rate, SampleRate::Hz44100);
    assert_eq!(h.encoding, Encoding::Stereo);
    assert_eq!(h.compression, Compression::XboxAdpcm);
    // The longest part: the first, 640 frames at 22,050 Hz (29 ms).
    assert!((28..=30).contains(&h.max_play_time), "{}", h.max_play_time);
    assert_ne!(h.extra_info, 0xffff, "the second permutation is voiced");
    let g = SoundGestalt::from_set(&set).unwrap();
    // The old rows stay; the new range and its two permutations follow.
    assert_eq!(g.count(blocks::PITCH_RANGES), 2);
    assert_eq!(h.first_pitch_range, 1);
    assert_eq!(g.count(blocks::PERMUTATIONS), 3);
    assert_eq!(g.element(blocks::PLAYBACKS, h.playback_index as usize), &[7; 0x38]);
    let second_perm = &g.flat[blocks::PERMUTATIONS][32..48];
    assert_eq!(second_perm[4] as i8, -6);
    let back = adpcm::decode(&adpcm_of(&set, &g, 2), 2).unwrap();
    assert!(back.len() >= 900 * 2);
}

/// The takes of a pitch range row of `g`, first and how many.
fn takes_of(g: &SoundGestalt, range: usize) -> (u16, u16) {
    let row = g.element(blocks::PITCH_RANGES, range);
    (u16::from_le_bytes([row[8], row[9]]), u16::from_le_bytes([row[10], row[11]]))
}

/// A sound that is added has every take its sidecar lists, each with its own
/// audio and mouth.
#[test]
fn an_added_sound_has_all_the_takes_its_sidecar_lists() {
    let said = "invented\\snd\\said";
    let (w1, w2) = (wav_of(&sines(1, 22_050, 640)), wav_of(&sines(1, 22_050, 1280)));
    let yaml = "class: unit_dialog\npermutations:\n  - file: sounds/b.wav\n    gain_db: 3\n    mouth: [7, 8]\n";
    let items = [("sound", "sounds/a.wav", Some(said), "all"), ("data", "sounds/a.sound.yaml", None, "all"), ("data", "sounds/b.wav", None, "all")];
    let files: [(&str, &[u8]); 3] = [("sounds/a.wav", &w1), ("sounds/a.sound.yaml", yaml.as_bytes()), ("sounds/b.wav", &w2)];
    let package = pkg("s", &[], &items, &files);
    assert_eq!(check_package(&package), vec![]);
    let mut set = base();
    build(&mut set, &[package], &target(), None).unwrap();
    let h = header_of(&set, said);
    assert_eq!((h.pitch_range_count, h.max_play_time), (1, 1280 * 1000 / 22_050), "as long as its longest take");
    let g = SoundGestalt::from_set(&set).unwrap();
    assert_eq!(takes_of(&g, 0), (0, 2));
    assert_eq!(g.element(blocks::PERMUTATIONS, 1)[4], 3);
    let back = read_back(&set, said);
    assert_eq!((back[0].1.len(), back[1].1.len()), (10 * 36, 20 * 36));
    assert_eq!((back[0].0.clone(), back[1].0.clone()), (None, Some(vec![7, 8])));

    // Other pitches are what a sound of the map has.
    let more = sound_edit::SoundDoc::from_yaml("permutations:\n- file: b.wav\n  range: 1\n").unwrap_err();
    assert!(more.contains("one pitch range"), "{more}");
}

/// A sound with several pitch ranges is written over whole: each range has
/// the takes given for it, and still the name and the pitches it had.
#[test]
fn a_sound_written_over_keeps_its_pitch_ranges() {
    use tag_writers::sounds::convert::snd;
    use tag_writers::sounds::gestalt::Nested;
    let mut g = SoundGestalt::default();
    let strings = [None, Some("low".to_owned()), Some("high".to_owned())];
    for id in [0x0300_0001u32, 0x0400_0002] {
        g.push(blocks::IMPORT_NAMES, &id.to_le_bytes(), false);
    }
    g.push(blocks::PITCH_RANGE_PARAMETERS, &[1; 10], false);
    g.push(blocks::PITCH_RANGE_PARAMETERS, &[2; 10], false);
    // Of another sound, then the two of this one.
    g.push(blocks::PITCH_RANGES, &[0; 12], false);
    g.push(blocks::PITCH_RANGES, &[0; 12], false);
    g.push(blocks::PITCH_RANGES, &[1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0], false);
    g.nested[blocks::PROMOTIONS].push(Nested { bytes: vec![0; 0x1c], children: Vec::new() });
    let mut old = [0u8; snd::LEN];
    old[snd::FIRST_PITCH_RANGE] = 1;
    old[snd::PITCH_RANGE_COUNT] = 2;
    old[snd::CUSTOM_PLAYBACK] = 0xff;
    let part = |range: usize| import::Part { range, ..import::Part::of("take", sines(1, 22_050, 640)) };

    let whole = import::replacement(&old, &g, &strings, &[part(0), part(1), part(1)], None).unwrap();
    let ranges: Vec<_> = whole.ranges.iter().map(|r| (r.name.as_str(), r.parameters[0], r.permutations.len())).collect();
    assert_eq!(ranges, [("low", 1, 1), ("high", 2, 2)]);
    assert_eq!(whole.header[snd::PITCH_RANGE_COUNT], 2);
    assert_eq!((whole.header[snd::PROMOTION], whole.header[snd::CUSTOM_PLAYBACK]), (0, 0xff));

    // Its promotion counts its ranges, so it goes with one of them.
    let less = import::replacement(&old, &g, &strings, &[part(0)], None).unwrap();
    assert_eq!((less.header[snd::PITCH_RANGE_COUNT], less.header[snd::PROMOTION]), (1, 0xff));
    // One it has not is refused, and so is one that is left out in the middle.
    let more = import::replacement(&old, &g, &strings, &[part(0), part(1), part(2)], None).unwrap_err();
    assert!(more.contains("the sound has 2"), "{more}");
    assert!(import::replacement(&old, &g, &strings, &[part(0), part(2)], None).is_err());
    assert!(sound_edit::SoundDoc::from_yaml("replace: true\npermutations:\n- file: b.wav\n  range: 2\n").is_err());
}

/// The rows a sound of two ranges gets in the map it is written over in.
#[test]
fn a_sidecar_says_which_pitch_range_a_take_is_of() {
    let boom = "invented\\snd\\boom";
    let wav = wav_of(&sines(1, 22_050, 640));
    let yaml = "replace: true\npermutations:\n- file: sounds/b.wav\n- file: sounds/c.wav\n  range: 1\n";
    let mut items = vec![("sound", "sounds/a.wav", Some(boom), "all"), ("data", "sounds/a.sound.yaml", None, "all")];
    items.extend(["sounds/b.wav", "sounds/c.wav"].map(|f| ("data", f, None, "all")));
    let files: [(&str, &[u8]); 4] = [("sounds/a.wav", &wav), ("sounds/a.sound.yaml", yaml.as_bytes()), ("sounds/b.wav", &wav), ("sounds/c.wav", &wav)];
    let package = pkg("s", &[], &items, &files);
    assert_eq!(check_package(&package), vec![]);
    let mut set = base_with_gestalt();
    let id = set.find(SND, boom).unwrap();
    if let Some(TagPayload::Built(b)) = set.tag_mut(id).map(|t| &mut t.payload) {
        b.bytes[8..0xb].copy_from_slice(&[0, 0, 2]);
    }
    build(&mut set, &[package], &target(), None).unwrap();
    let h = header_of(&set, boom);
    let g = SoundGestalt::from_set(&set).unwrap();
    // The base has a range and a permutation of its own before them.
    assert_eq!((h.first_pitch_range, h.pitch_range_count), (1, 2));
    assert_eq!((takes_of(&g, 1), takes_of(&g, 2)), ((1, 2), (3, 1)));
}

/// A sidecar's `distance` and `pitch_cents` are the sound's own, over the
/// base's row or its class's, for a sound written over and for a new one.
#[test]
fn a_sidecar_says_how_far_a_sound_is_heard_and_how_its_pitch_varies() {
    let wav = wav_of(&sines(1, 22_050, 640));
    for (path, replace) in [("invented\\snd\\boom", true), ("invented\\snd\\new", false)] {
        let yaml = format!("replace: {replace}\ndistance: [2, 30]\npitch_cents: [-100, 50]\n");
        let pkg = pkg(
            "s",
            &[],
            &[("sound", "sounds/a.wav", Some(path), "all"), ("data", "sounds/a.sound.yaml", None, "all")],
            &[("sounds/a.wav", wav.as_slice()), ("sounds/a.sound.yaml", yaml.as_bytes())],
        );
        let mut set = base_with_gestalt();
        build(&mut set, &[pkg], &target(), None).unwrap();
        let h = header_of(&set, path);
        assert_eq!(h.flags & 0x0c00, 0, "its distances are not its class's");
        let g = SoundGestalt::from_set(&set).unwrap();
        let row = g.element(blocks::PLAYBACKS, h.playback_index as usize);
        let float = |at: usize| f32::from_le_bytes(row[at..at + 4].try_into().unwrap());
        assert_eq!([float(0), float(4)], [2.0, 30.0]);
        assert_eq!(row[0x18..0x1c], [0x9c, 0xff, 50, 0], "-100 and 50 cents");
    }
    assert!(sound_edit::SoundDoc::from_yaml("distance: [30, 2]\n").is_err());
}

/// A sidecar's mouth keys are the added sound's curve, at its length.
#[test]
fn an_added_sound_is_voiced_by_its_mouth_keys() {
    let said = "invented\\snd\\said";
    let wav = wav_of(&sines(1, 22_050, 2205));
    let voiced = |yaml: &str| {
        let pkg = pkg(
            "s",
            &[],
            &[
                ("sound", "sounds/a.wav", Some(said), "all"),
                ("data", "sounds/a.sound.yaml", None, "all"),
            ],
            &[
                ("sounds/a.wav", wav.as_slice()),
                ("sounds/a.sound.yaml", yaml.as_bytes()),
            ],
        );
        let mut set = base_with_gestalt();
        build(&mut set, &[pkg], &target(), None).unwrap();
        header_of(&set, said).extra_info != 0xffff
    };
    assert!(voiced("mouth:\n  open: 1\n"));
    assert!(voiced("mouth: {}\n"), "a closed mouth is still a mouth");
    assert!(!voiced("edits: []\n"));
}

/// `replace: true` names a sound the map must have, and a second package
/// replacing the same sound is refused naming the first.
#[test]
fn a_replace_of_a_missing_or_replaced_sound_is_refused() {
    let wav = wav_of(&sines(1, 22_050, 200));
    let with = |id: &str, tag: &str| {
        pkg(
            id,
            &[],
            &[
                ("sound", "sounds/a.wav", Some(tag), "all"),
                ("data", "sounds/a.sound.yaml", None, "all"),
            ],
            &[("sounds/a.wav", wav.as_slice()), ("sounds/a.sound.yaml", &b"replace: true\n"[..])],
        )
    };
    let err = build(&mut base_with_gestalt(), &[with("s", "invented\\snd\\nope")], &target(), None)
        .unwrap_err();
    assert!(err.why.contains("no tag"), "{err}");
    // `build` stops at a refusal (a set build would turn the second off).
    let err = build(
        &mut base_with_gestalt(),
        &[with("first", "invented\\snd\\boom"), with("second", "invented\\snd\\boom")],
        &target(),
        None,
    )
    .unwrap_err();
    assert!(err.why.contains("already overrides"), "{err}");
}

/// A built map as the game's reader has it.
struct Built(Vec<u8>);

impl tags::sound::ResourceReader for Built {
    fn check(&self, at: map::RawPointer, size: u32) -> tags::Result<()> {
        assert_eq!(at.file, map::ResourceFile::Local);
        assert!(at.offset as usize + size as usize <= self.0.len(), "the resource is in the map");
        Ok(())
    }

    fn read_raw(&mut self, at: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.check(at, size)?;
        Ok(self.0[at.offset as usize..][..size as usize].to_vec())
    }
}

/// The mouth curve and the encoded audio of each take of the sound at
/// `path`, read out of the map file `set` builds to.
fn read_back(set: &TagSet, path: &str) -> Vec<(Option<Vec<u8>>, Vec<u8>)> {
    let mut file = Built(set.build().expect("the invented map builds").0);
    let mut map = map::Map::from_reader(std::io::Cursor::new(file.0.clone())).unwrap();
    let id = map.tags().iter().find(|t| t.group == SND && t.name.as_deref() == Some(path)).expect("the sound is there").id;
    let header = tags::sound::read_header(&mut map, id).unwrap();
    let gestalt = tags::sound::Gestalt::read(&mut map).unwrap();
    let sound = gestalt.resolve(&header).unwrap();
    let takes = sound.ranges.iter().flat_map(|r| &r.permutations);
    takes
        .map(|p| {
            let curve = gestalt.mouth_curve(&header, p, &mut file).unwrap();
            (curve, gestalt.read_encoded(p, &mut file).unwrap())
        })
        .collect()
}

/// A package that gives the sound at `tag` the mouths of `yaml`.
fn mouths(tag: &str, yaml: &str) -> Loaded {
    pkg("mouths", &[], &[("sound", "sources/mouths/a.mouth.yaml", Some(tag), "all")], &[("sources/mouths/a.mouth.yaml", yaml.as_bytes())])
}

#[test]
fn an_added_lines_mouth_reads_back_out_of_the_built_map() {
    let said = "invented\\snd\\said";
    let wav = wav_of(&sines(1, 22_050, 2205));
    let files: [(&str, &[u8]); 2] = [("sounds/a.wav", &wav), ("sounds/a.sound.yaml", b"class: mission_dialog\nmouth: [0, 128, 255]\n")];
    let items = [("sound", "sounds/a.wav", Some(said), "all"), ("data", "sounds/a.sound.yaml", None, "all")];
    let mut set = base();
    build(&mut set, &[pkg("s", &[], &items, &files)], &target(), None).unwrap();
    assert!(import::speaks(header_of(&set, said).class), "the game reads the mouth of its class");
    let back = read_back(&set, said);
    assert_eq!(back[0].0.as_deref(), Some(&[0, 128, 255][..]));
}

/// The takes of a sound that came without a mouth are given one: what is
/// read back is the curve, and the audio, the other takes and the tag's
/// datum are as they were.
#[test]
fn a_sound_that_came_without_a_mouth_is_given_one_in_place() {
    let boom = "invented\\snd\\boom";
    let (w1, w2) = (wav_of(&sines(1, 22_050, 640)), wav_of(&sines(1, 22_050, 90_000)));
    let yaml = "replace: true\nclass: unit_dialog\npermutations:\n  - file: sounds/b.wav\n";
    let items = [
        ("sound", "sounds/a.wav", Some(boom), "all"),
        ("data", "sounds/a.sound.yaml", None, "all"),
        ("sound", "sounds/b.wav", None, "all"),
    ];
    let files: [(&str, &[u8]); 3] = [("sounds/a.wav", &w1), ("sounds/a.sound.yaml", yaml.as_bytes()), ("sounds/b.wav", &w2)];
    let mut set = base();
    build(&mut set, &[pkg("s", &[], &items, &files)], &target(), None).unwrap();
    let id = set.find(SND, boom);
    let came = read_back(&set, boom);
    assert_eq!((came[0].0.is_none(), came[1].0.is_none()), (true, true));

    // The second take is 90,000 frames: more than one chunk of audio, and
    // still one curve.
    let long = mouths(boom, "takes:\n- permutation: 1\n  curve: [1, 2, 3, 4, 5]\n");
    assert_eq!(check_package(&long), vec![]);
    let report = build(&mut set, &[long], &target(), None).unwrap();
    assert!(report.added.is_empty() && report.replaced.is_empty(), "{report:?}");
    assert!(report.changed.contains(&TagKey::new(SND, boom)));
    let once = read_back(&set, boom);
    assert_eq!((once[0].0.clone(), once[1].0.clone()), (None, Some(vec![1, 2, 3, 4, 5])));
    assert_eq!((&once[0].1, &once[1].1), (&came[0].1, &came[1].1), "the audio is as it was");
    assert_eq!(set.find(SND, boom), id, "the sound keeps its datum");

    // Then the first: the second keeps the one it has now.
    build(&mut set, &[mouths(boom, "takes:\n- curve: [7, 8]\n")], &target(), None).unwrap();
    let both = read_back(&set, boom);
    assert_eq!((both[0].0.clone(), both[1].0.clone()), (Some(vec![7, 8]), Some(vec![1, 2, 3, 4, 5])));
    assert_eq!(both[1].1, came[1].1);
}

/// A sound that came with a mouth for each take is given another for one of
/// them: the other take keeps its own, and built twice the map is the same.
#[test]
fn a_mouth_is_given_over_the_one_a_sound_came_with() {
    let boom = "invented\\snd\\boom";
    let (w1, w2) = (wav_of(&sines(1, 22_050, 2205)), wav_of(&sines(1, 22_050, 2205)));
    let yaml = "replace: true\nclass: unit_dialog\nmouth: [10, 20, 30]\npermutations:\n  - file: sounds/b.wav\n";
    let items = [
        ("sound", "sounds/a.wav", Some(boom), "all"),
        ("data", "sounds/a.sound.yaml", None, "all"),
        ("sound", "sounds/b.wav", None, "all"),
    ];
    let files: [(&str, &[u8]); 3] = [("sounds/a.wav", &w1), ("sounds/a.sound.yaml", yaml.as_bytes()), ("sounds/b.wav", &w2)];
    let came = || {
        let mut set = base();
        build(&mut set, &[pkg("s", &[], &items, &files)], &target(), None).unwrap();
        build(&mut set, &[mouths(boom, "takes:\n- permutation: 1\n  curve: [40, 50, 60]\n")], &target(), None).unwrap();
        set
    };
    let first = read_back(&came(), boom);
    assert_eq!((first[0].0.as_deref(), first[1].0.as_deref()), (Some(&[10, 20, 30][..]), Some(&[40, 50, 60][..])));
    let given = || {
        let mut set = came();
        build(&mut set, &[mouths(boom, "takes:\n- curve: [7, 0, 9]\n")], &target(), None).unwrap();
        set
    };
    let (one, two) = (given(), given());
    let over = read_back(&one, boom);
    assert_eq!((over[0].0.as_deref(), over[1].0.as_deref()), (Some(&[7, 0, 9][..]), Some(&[40, 50, 60][..])));
    assert_eq!((&over[0].1, &over[1].1), (&first[0].1, &first[1].1), "the audio is as it was");
    assert!(one.build().unwrap().0 == two.build().unwrap().0, "built twice, the same");
}

/// A facial sequence the take has stays beside the curve it is given.
#[test]
fn a_facial_sequence_stays_when_a_take_is_given_a_mouth() {
    let boom = "invented\\snd\\boom";
    let wav = wav_of(&sines(1, 22_050, 640));
    let items = [("sound", "sounds/a.wav", Some(boom), "all"), ("data", "sounds/a.sound.yaml", None, "all")];
    let files: [(&str, &[u8]); 2] = [("sounds/a.wav", &wav), ("sounds/a.sound.yaml", b"replace: true\nmouth: [9, 9, 9, 9, 9, 9]\n")];
    let mut set = base();
    build(&mut set, &[pkg("s", &[], &items, &files)], &target(), None).unwrap();
    // The curve's last four bytes stand for a sequence.
    let resource = |set: &TagSet| {
        let g = SoundGestalt::from_set(set).unwrap();
        g.extra_raws[&usize::from(header_of(set, boom).extra_info)].0
    };
    let at = resource(&set);
    let raw = &mut set.raw[at].bytes;
    let row = raw.len() - 4 - 16;
    raw[row..row + 16].copy_from_slice(&[0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0]);
    raw[0x18 + 4 + 2..0x18 + 4 + 6].copy_from_slice(b"face");
    build(&mut set, &[mouths(boom, "takes:\n- curve: [1, 2, 3]\n")], &target(), None).unwrap();
    assert_eq!(read_back(&set, boom)[0].0.as_deref(), Some(&[1, 2, 3][..]));
    let raw = &set.raw[resource(&set)].bytes;
    let row = &raw[raw.len() - 4 - 16..raw.len() - 4];
    let word = |at: usize| u32::from_le_bytes(row[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!((word(8), word(12)), (4, 4), "on a whole word, past the curve");
    assert_eq!(&raw[0x18 + 4 + word(8)..][..4], b"face");
}

/// A build has no shared cache to read: a sound with its mouths in one is
/// given them all.
#[test]
fn a_sound_with_its_mouths_in_a_shared_cache_is_given_a_copy_of_them() {
    let boom = "invented\\snd\\boom";
    let wav = wav_of(&sines(1, 22_050, 640));
    let items = [("sound", "sounds/a.wav", Some(boom), "all"), ("data", "sounds/a.sound.yaml", None, "all")];
    let files: [(&str, &[u8]); 2] = [("sounds/a.wav", &wav), ("sounds/a.sound.yaml", b"replace: true\nmouth: [9, 9, 9]\n")];
    let mut set = base();
    build(&mut set, &[pkg("s", &[], &items, &files)], &target(), None).unwrap();
    let mut g = SoundGestalt::from_set(&set).unwrap();
    let index = usize::from(header_of(&set, boom).extra_info);
    g.extra_raws.remove(&index);
    let away = map::RawPointer { file: map::ResourceFile::SinglePlayerShared, offset: 0x1000 };
    g.nested[blocks::EXTRA_INFOS][index].bytes[8..12].copy_from_slice(&away.encode().to_le_bytes());
    g.install(&mut set, "invented\\gestalt").unwrap();

    let why = build(&mut set, &[mouths(boom, "takes:\n- curve: [1, 2, 3]\n")], &target(), None).unwrap_err().why;
    assert!(why.contains("shared cache") && why.contains("whole: true"), "{why}");
    let whole = "whole: true\ntakes:\n- curve: [1, 0, 3]\n  facial: [102, 97, 99, 101]\n";
    build(&mut set, &[mouths(boom, whole)], &target(), None).unwrap();
    assert_eq!(read_back(&set, boom)[0].0.as_deref(), Some(&[1, 0, 3][..]));
    let g = SoundGestalt::from_set(&set).unwrap();
    let raw = &set.raw[g.extra_raws[&usize::from(header_of(&set, boom).extra_info)].0].bytes;
    assert!(raw.windows(4).any(|w| w == b"face"), "with the sequence beside it");
}

#[test]
fn a_mouth_for_what_is_not_there_is_refused_by_name() {
    let boom = "invented\\snd\\boom";
    let refused = |package: Loaded| {
        let mut set = base_with_gestalt();
        let id = set.find(SND, boom).unwrap();
        if let Some(TagPayload::Built(b)) = set.tag_mut(id).map(|t| &mut t.payload) {
            b.bytes[0xe..0x10].fill(0xff); // no extra info
        }
        build(&mut set, &[package], &target(), None).unwrap_err().why
    };
    let why = refused(mouths("invented\\snd\\nope", "takes:\n- curve: [1]\n"));
    assert!(why.contains("no tag"), "{why}");
    let why = refused(mouths(boom, "takes:\n- permutation: 3\n  curve: [1]\n"));
    assert!(why.contains("no permutation 3 in pitch range 0"), "{why}");
    let found = check_package(&mouths(boom, "takes: []\n"));
    assert!(found[0].what.contains("no take"), "{found:?}");
}

#[test]
fn a_looping_sound_of_the_package_plays_the_sounds_before_it() {
    use crate::loop_file::{LoopFile, TRACKS};
    use map::build::FixupKind;
    let mut file = LoopFile::default();
    file.grow(TRACKS, 1);
    file.put_sound("tracks[0].sound_loop", "invented\\hum_loop");
    file.put_sound("tracks[0].sound_out", "invented\\hum_end");
    file.put("tracks[0].fade_out", 0.25);
    file.put("distance_bounds", vec![1.0, 20.0]);
    let text = file.text().unwrap();
    let wav = wav_of(&sines(1, 22_050, 300));
    let build_in = |items: [(&str, &str, &str); 3]| {
        let list = items.map(|(kind, file, tag)| (kind, file, Some(tag), "all"));
        let files = items.map(|(kind, file, _)| (file, if kind == "tag" { text.as_bytes() } else { wav.as_slice() }));
        let package = pkg("s", &[], &list, &files);
        assert_eq!(check_package(&package), vec![]);
        let mut set = base();
        build(&mut set, &[package], &target(), None).map(|_| set)
    };
    let parts = [("sound", "loop.wav", "invented\\hum_loop"), ("sound", "end.wav", "invented\\hum_end")];
    let hum = ("tag", "hum.lsnd.yaml", "invented\\hum");
    let set = build_in([parts[0], parts[1], hum]).unwrap();
    let id = set.find(FourCC(*b"lsnd"), "invented\\hum").unwrap();
    let TagPayload::Built(root) = &set.tag(id).unwrap().payload else { panic!("not built") };
    let float = |bytes: &[u8], at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!([float(&root.bytes, 0xc), float(&root.bytes, 0x10)], [1.0, 20.0]);
    let Some(FixupKind::Block { count: 1, child: track }) = root.fixups.iter().find(|f| f.offset == 0x1c).map(|f| &f.kind) else {
        panic!("no track: {:?}", root.fixups);
    };
    assert_eq!(float(&track.bytes, 0x10), 0.25);
    let plays: Vec<_> = track.fixups.iter().filter_map(|f| if let FixupKind::TagRef(t) = f.kind { Some((f.offset, t)) } else { None }).collect();
    let named = |path: &str| set.find(SND, path).unwrap();
    assert_eq!(plays, [(0x1c, named("invented\\hum_loop")), (0x24, named("invented\\hum_end"))]);
    // Before the sounds it names, they are not there yet.
    assert!(build_in([hum, parts[0], parts[1]]).is_err());
}

#[test]
fn a_game_sound_sidecar_sets_its_format_and_volume_variation() {
    let wave = wav_of(&sines(2, 44_100, 1000));
    let yaml = b"class: weapon_fire\nformat: {rate: 22050, channels: 1}\nvolume_db: [-6.0, -2.0]\n";
    let name = "invented\\snd\\variation";
    let package = pkg(
        "s",
        &[],
        &[
            ("sound", "sounds/a.wav", Some(name), "all"),
            ("data", "sounds/a.sound.yaml", None, "all"),
        ],
        &[("sounds/a.wav", &wave), ("sounds/a.sound.yaml", yaml)],
    );
    let mut set = base();
    build(&mut set, &[package], &target(), None).unwrap();
    let header = header_of(&set, name);
    assert_eq!(header.sample_rate, SampleRate::Hz22050);
    assert_eq!(header.compression, Compression::XboxAdpcm);
    assert_eq!(header.encoding, Encoding::Mono);
    let gestalt = SoundGestalt::from_set(&set).unwrap();
    let row = gestalt.element(blocks::PLAYBACKS, usize::from(header.playback_index));
    let float = |at| f32::from_le_bytes(row[at..at + 4].try_into().unwrap());
    assert_eq!((float(0x10), float(0x14)), (-6.0, 4.0));
}

/// A level whose gestalt has two promotions with one timer list between them,
/// as a level built from the store can hold, takes a package of several new
/// sounds; the timers are then each promotion's own.
#[test]
fn new_sounds_join_a_gestalt_that_shares_a_list() {
    use map::build::{Block, FixupKind};
    use tag_writers::sounds::gestalt::{Child, Nested};
    let mut set = base();
    let mut g = SoundGestalt::default();
    for _ in 0..2 {
        g.nested[blocks::PROMOTIONS].push(Nested {
            bytes: vec![0; 0x1c],
            children: vec![
                Child { count: 1, bytes: vec![0; 0x10] },
                Child { count: 1, bytes: vec![0; 4] },
            ],
        });
    }
    let id = g.install(&mut set, "invented\\gestalt").unwrap();
    fn list(b: &mut Block, at: u32, change: &mut dyn FnMut(&mut Block)) {
        for f in b.fixups.iter_mut().filter(|f| f.offset == at) {
            let FixupKind::Block { child, .. } = &mut f.kind else {
                panic!("a list");
            };
            change(child);
        }
    }
    let TagPayload::Built(root) = &mut set.tag_mut(id).unwrap().payload else {
        panic!("not built");
    };
    list(root, blocks::PROMOTIONS as u32 * 8, &mut |promotions| {
        for n in 0..2 {
            list(promotions, n * 0x1c + 8, &mut |timers| timers.share = Some(7));
        }
    });
    let bytes = set.build().unwrap().0;

    let wav = wav_of(&sines(1, 22_050, 1000));
    let new = ["invented\\snd\\a", "invented\\snd\\b", "invented\\snd\\c"];
    let package = sounds("s", &[
        ("a.wav", new[0], wav.as_slice()),
        ("b.wav", new[1], wav.as_slice()),
        ("c.wav", new[2], wav.as_slice()),
    ]);
    let ours: std::collections::BTreeSet<String> = ["s".to_owned()].into();
    let built = crate::build_map_settled(&bytes, &[package], &target(), &ours, None).unwrap();
    let mut map = map::Map::from_reader(std::io::Cursor::new(&built.bytes)).unwrap();
    let set = TagSet::from_map(&mut map).unwrap();
    for path in new {
        assert!(set.find(SND, path).is_some(), "{path}");
    }
    let after = SoundGestalt::from_set(&set).unwrap();
    assert_eq!(after.nested[blocks::PROMOTIONS], g.nested[blocks::PROMOTIONS]);
    assert_eq!(after.count(blocks::PITCH_RANGES), 3);
    let ugh = set.tag(SoundGestalt::slot(&set).map(|s| set.slots[s].tag.as_ref().unwrap().id).unwrap()).unwrap();
    let TagPayload::Pinned { address, bytes } = &ugh.payload else {
        panic!("a map's tags are pinned");
    };
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let rows = (word(blocks::PROMOTIONS * 8 + 4) - address) as usize;
    assert_ne!(word(rows + 0xc), word(rows + 0x1c + 0xc), "a timer each");
}
