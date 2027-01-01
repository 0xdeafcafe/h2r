//! Tests: Halo 3 sounds, looping sounds and sound environments as Halo 2's,
//! on invented sounds; and (ignored) Guardian's two background sounds.

use std::collections::HashMap;

use h1_assets::sounds::convert::snd;
use h3_map::mouth::{Face, Key, Mouth};
use h3_map::sound::{Chunk, Codec, Permutation, PitchRange, Playback, Sound};
use map::build::FixupKind;
use map::{FourCC, TagId};

use crate::sounds::{
    DetailSource, LoopSource, TrackSource, convert, environment, facial_sequence, from_pcm, h2_class, looping,
    mix_down, stored_rate,
};

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn permutation(name: &str) -> Permutation {
    Permutation {
        name: name.into(),
        skip_fraction: 0,
        gain: 0,
        sample_size: 0,
        chunks: Vec::<Chunk>::new(),
        mouth: Mouth::default(),
    }
}

/// An invented sound: `perms` permutations in one pitch range.
fn sound(encoding: u8, rate: u8, perms: usize) -> Sound {
    Sound {
        name: "sound\\levels\\invented\\loop".into(),
        flags: 0x9,
        class: 33,
        codec: Codec {
            sample_rate: rate,
            encoding,
            compression: 7,
        },
        playback: Some(Playback {
            distance: [0.0, 0.0],
            cone: [std::f32::consts::PI, std::f32::consts::PI],
            ..Playback::default()
        }),
        scale: None,
        max_play_time: 0,
        resource: 0,
        ranges: vec![PitchRange {
            name: "default".into(),
            parameters: Some([0; 7]),
            required: 1,
            permutations: (0..perms).map(|k| permutation(&format!("p{k}"))).collect(),
        }],
    }
}

fn pcm(channels: u16, rate: u32, frames: usize) -> xma::Pcm {
    xma::Pcm {
        channels,
        sample_rate: rate,
        samples: (0..frames * usize::from(channels))
            .map(|i| ((i % 50) as f32 - 25.0) / 100.0)
            .collect(),
    }
}

#[test]
fn sound_reuse_follows_resolved_samples_and_metadata_across_maps() {
    use crate::sounds::sound_fingerprint;

    let mut original = sound(1, 1, 1);
    original.ranges[0].permutations[0].chunks.push(Chunk {
        offset: 0,
        size: 2,
        flags: 0,
        buffer_start: 0,
        buffer_end: 64,
    });
    let digest = |s: &Sound| sound_fingerprint(s, &[1, 2, 3, 4], 17);
    let expected = digest(&original);
    original.resource = 42;
    assert_eq!(digest(&original), expected, "same samples in another zone slot");
    assert_ne!(sound_fingerprint(&original, &[1, 9, 3, 4], 17), expected);
    assert_ne!(sound_fingerprint(&original, &[1, 2, 3, 4], 18), expected);

    let changed = |edit: fn(&mut Sound)| {
        let mut other = original.clone();
        edit(&mut other);
        assert_ne!(digest(&other), expected, "{other:?}");
    };
    changed(|s| s.name.push('x'));
    changed(|s| s.flags ^= 1);
    changed(|s| s.class += 1);
    changed(|s| s.codec.sample_rate += 1);
    changed(|s| s.playback.as_mut().unwrap().distance[1] += 1.0);
    changed(|s| s.scale = Some(Default::default()));
    changed(|s| s.ranges[0].parameters.as_mut().unwrap()[0] += 1);
    changed(|s| s.ranges[0].permutations[0].gain += 1);
    changed(|s| s.ranges[0].permutations[0].chunks[0].offset += 1);
    changed(|s| s.ranges[0].permutations[0].chunks[0].buffer_end += 1);
    changed(|s| s.ranges[0].permutations[0].mouth.curve.push(1));
    changed(|s| s.ranges[0].permutations[0].mouth.face = Some(nods()));
}

/// A face that makes shape 4, and shape 9 as it stops.
fn nods() -> Face {
    let key = |ms, phonemes, weights| Key { ms, phonemes, weights };
    let keys = vec![
        key(-250, [0, 1, 2], [0, 0, 0]),
        key(-100, [0, 0, 0], [0, 0, 0]),
        key(0, [4, 9, 0], [127, 0, 0]),
        key(500, [9, 0, 0], [127, 0, 0]),
        key(900, [0, 0, 0], [0, 0, 0]),
    ];
    Face { span: [-0.25, 1.0], fade: [0.16, 0.22], keys }
}

#[test]
fn a_face_is_a_track_for_each_shape_in_halo_2s_sequence() {
    let b = facial_sequence(&nods());
    assert_eq!((u16_at(&b, 0), u16_at(&b, 2)), (16, 0x96c));
    assert_eq!(f32_at(&b, 0xc), 0.001);
    let track = |t: usize| {
        let (count, first) = (u16_at(&b, 0x10 + 4 * t) as usize, u16_at(&b, 0x12 + 4 * t) as usize);
        let key = |k: usize| (u16_at(&b, 0x50 + 4 * k) as i16, u16_at(&b, 0x52 + 4 * k) as i16);
        (first..first + count).map(key).collect::<Vec<_>>()
    };
    assert_eq!(track(4), [(-100, 0), (0, 10_000), (500, 0)]);
    assert_eq!(track(9), [(0, 0), (500, 10_000), (900, 0)]);
    assert!((0..16).filter(|t| ![4, 9].contains(t)).all(|t| track(t).is_empty()));
    assert_eq!(b.len(), 0x50 + 4 * 6);
}

#[test]
fn a_line_carries_its_mouth_and_a_silent_sound_none() {
    let mut s = sound(0, 1, 2);
    s.ranges[0].permutations[1].mouth = Mouth { curve: vec![0, 90, 255], face: Some(nods()) };
    let out = from_pcm(&s, vec![vec![pcm(1, 44_100, 64), pcm(1, 44_100, 64)]]).unwrap();
    let [quiet, said] = &out.sound.ranges[0].permutations[..] else { panic!("two takes") };
    assert!(quiet.mouth.is_empty() && quiet.facial.is_empty());
    assert_eq!(said.mouth, [0, 90, 255]);
    assert_eq!(said.facial, facial_sequence(&nods()));
}

#[test]
fn a_class_halo_2_numbers_the_same_is_kept_and_one_it_lacks_is_named() {
    assert_eq!(h2_class(33).unwrap(), 33, "ambient_nature");
    assert_eq!(h2_class(50).unwrap(), 50, "game_event");
    let e = h2_class(60).unwrap_err().to_string();
    assert!(e.contains("class 60"), "{e}");
}

#[test]
fn halo_3_only_classes_take_the_nearest_halo_2_class() {
    assert_eq!(h2_class(35).unwrap(), 34, "ambient_stationary -> ambient_machinery");
    assert_eq!(h2_class(3).unwrap(), 1, "detonation lod -> projectile_detonation");
    assert_eq!(h2_class(15).unwrap(), 14);
    assert_eq!(h2_class(41).unwrap(), 50, "game_event");
    for n in 0..54u8 {
        let c = h2_class(n).unwrap();
        assert!(h1_assets::sounds::class::H2_NAMES[usize::from(c)].is_some(), "{n} -> {c}");
    }
}

#[test]
fn rates_halo_2_has_are_kept_and_48_khz_is_stored_at_44_1() {
    assert_eq!(stored_rate(22_050), (0, 22_050));
    assert_eq!(stored_rate(32_000), (2, 32_000));
    assert_eq!(stored_rate(44_100), (1, 44_100));
    assert_eq!(stored_rate(48_000), (1, 44_100));
}

#[test]
fn four_channels_mix_to_stereo_each_side_front_and_rear() {
    let (ch, out) = mix_down(&[1.0, 0.5, 0.0, -0.5, 0.2, 0.2, 0.4, 0.4], 4).unwrap();
    assert_eq!(ch, 2);
    assert_eq!(out, [0.5, 0.0, 0.3, 0.3]);
    assert_eq!(mix_down(&[0.1, 0.2], 2).unwrap(), (2, vec![0.1, 0.2]));
    assert!(mix_down(&[0.0; 3], 3).unwrap_err().to_string().contains("3 channels"));
}

#[test]
fn a_stereo_xma2_sound_becomes_stereo_adpcm_of_whole_blocks() {
    let s = sound(1, 1, 2);
    let out = from_pcm(&s, vec![vec![pcm(2, 44_100, 128), pcm(2, 44_100, 100)]]).unwrap();
    let h = &out.sound.header;
    assert_eq!(h[snd::CLASS], 33);
    assert_eq!(h[snd::SAMPLE_RATE], 1, "44,100 Hz");
    assert_eq!(h[snd::ENCODING], 1, "stereo");
    assert_eq!(h[snd::COMPRESSION], 1, "Xbox ADPCM");
    assert_eq!(h[snd::PITCH_RANGE_COUNT], 1);
    assert_eq!(h[snd::PROMOTION], 0xff);
    let flags = u16_at(h, snd::FLAGS);
    assert_eq!(flags & 1, 1, "fit to ADPCM block size kept");
    assert_eq!(flags & 8, 0, "Halo 3's internal bit dropped");
    assert_ne!(flags & snd::CLASS_MIN_DISTANCE, 0);
    assert_ne!(flags & snd::CLASS_MAX_DISTANCE, 0);
    assert_ne!(flags & snd::NO_CONE, 0);
    let perms = &out.sound.ranges[0].permutations;
    assert_eq!(perms.len(), 2);
    // 72 bytes per stereo block of 64 frames; 100 frames pad to two blocks.
    assert_eq!(perms[0].size(), 2 * 72);
    assert_eq!(perms[1].size(), 2 * 72);
    assert_eq!(out.report.permutations[0].padded, 0);
    assert_eq!(out.report.permutations[1].padded, 28);
    assert_eq!(perms[0].time_ms, 2, "128 frames at 44.1 kHz");
    assert_eq!(u32_at(h, snd::MAX_PLAY_TIME), 2);
    assert!(out.report.notes.is_empty());
    // One pitch range: no parameters, as the Halo 1 import writes it.
    assert_eq!(out.sound.ranges[0].parameters, [0; 10]);
    // The playback element: the cone's half angles at +0x1c, +0x20.
    assert_eq!(f32_at(&out.sound.playback, 0x1c), std::f32::consts::PI);
    // The scale: no element, skip modifiers 1.
    assert_eq!(f32_at(&out.sound.scale, 0x0c), 1.0);
}

#[test]
fn a_four_channel_sound_is_stored_stereo_and_says_so() {
    let s = sound(2, 1, 1);
    let out = from_pcm(&s, vec![vec![pcm(4, 44_100, 64)]]).unwrap();
    assert_eq!(out.sound.header[snd::ENCODING], 1);
    assert_eq!(out.report.permutations[0].channels, (4, 2));
    assert_eq!(out.report.notes, ["mixed 4 channels to 2"]);
}

#[test]
fn a_48_khz_sound_is_resampled_to_44_1() {
    let s = sound(0, 3, 1);
    let out = from_pcm(&s, vec![vec![pcm(1, 48_000, 4800)]]).unwrap();
    assert_eq!(out.sound.header[snd::SAMPLE_RATE], 1);
    assert_eq!(out.report.rates, (48_000, 44_100));
    assert!((out.report.permutations[0].frames as i64 - 4410).abs() <= 1);
    assert_eq!(out.report.notes, ["resampled 48000 Hz to 44100 Hz"]);
}

#[test]
fn half_rate_keeps_the_declared_sample_window_without_resampling() {
    // A silent mono frame. 43 bits, shared 512-sample block, gain 0,
    // start trim 512, no end trim, fill, reserved or coefficient bits.
    let mut bytes = vec![0; xma::PACKET_BYTES];
    bytes[0] = 1 << 2;
    let frame = (43u64 << 49) | (1 << 48) | (0b111 << 36);
    bytes[4..12].copy_from_slice(&frame.to_be_bytes());
    let normal = xma::Format {
        channels: 1,
        sample_rate: 44_100,
    };
    assert_eq!(xma::decode(&bytes, &normal).unwrap().frames(), 0);

    let mut s = sound(0, 0, 1);
    let p = &mut s.ranges[0].permutations[0];
    p.sample_size = 128;
    p.chunks.push(Chunk {
        offset: 0,
        size: bytes.len() as u32,
        flags: 0,
        buffer_start: 384,
        buffer_end: 512,
    });
    let out = convert(&s, |_| Ok(bytes.clone())).unwrap();
    assert_eq!(out.sound.header[snd::SAMPLE_RATE], 0);
    assert_eq!(out.report.rates, (22_050, 22_050));
    assert_eq!(out.report.permutations[0].frames, 128);
    assert_eq!(out.report.longest_ms(), 5);
    assert!(out.report.notes.is_empty());

    s.ranges[0].permutations[0].sample_size = 127;
    let err = convert(&s, |_| Ok(bytes.clone())).unwrap_err().to_string();
    assert!(err.contains("inconsistent half-rate sample range"), "{err}");
    s.ranges[0].permutations[0].chunks[0].buffer_end = 511;
    let err = convert(&s, |_| Ok(bytes.clone())).unwrap_err().to_string();
    assert!(err.contains("decoded length disagrees"), "{err}");
}

#[test]
fn a_sound_in_another_codec_is_a_named_error() {
    let mut s = sound(1, 1, 1);
    s.codec.compression = 1;
    let e = convert(&s, |_| Ok(Vec::new())).unwrap_err().to_string();
    assert!(e.contains("compression 1"), "{e}");
}

#[test]
fn only_an_entirely_null_adpcm_table_is_an_empty_sound() {
    let mut s = sound(0, 1, 2);
    s.codec.compression = 1;
    for p in &mut s.ranges[0].permutations {
        p.chunks.push(Chunk {
            offset: u32::MAX,
            size: 0,
            flags: 0,
            buffer_start: 0,
            buffer_end: 0,
        });
    }
    let read = |s: &Sound| convert(s, |_| panic!("no sample span")).unwrap_err();
    assert!(matches!(read(&s), crate::Error::EmptySound(_)));
    s.ranges[0].permutations[1].chunks[0].size = 36;
    assert!(matches!(read(&s), crate::Error::Unsupported(_)));
    s.ranges[0].permutations[1].chunks[0].size = 0;
    s.ranges[0].permutations[1].sample_size = 64;
    assert!(matches!(read(&s), crate::Error::Unsupported(_)));
}

fn guardian_like() -> LoopSource {
    let snd = |n: &str| Some(format!("sound\\levels\\x\\{n}"));
    LoopSource {
        name: "sound\\levels\\x\\x".into(),
        flags: 48,
        distance: [0.9, 60.0],
        damage: None,
        tracks: vec![
            TrackSource {
                flags: 8,
                gain: -18.0,
                fades: [0.0, 0.0],
                sounds: [None, snd("front"), None, None, None],
                output_effect: 1,
                transitions: [None, None],
                alternate: [0.0, 0.0],
            },
            TrackSource {
                flags: 0,
                gain: -18.0,
                fades: [0.0, 0.0],
                sounds: [None, snd("rear"), None, None, None],
                output_effect: 2,
                transitions: [None, None],
                alternate: [0.0, 0.0],
            },
        ],
        details: vec![
            DetailSource {
                sound: snd("quad_details"),
                period: [6.0, 12.0],
                gain: -10.0,
                flags: 20,
                yaw: [-3.0, 3.0],
                pitch: [-1.5, 1.5],
                distance: [0.0, 0.0],
            },
            DetailSource {
                sound: snd("broken"),
                period: [1.0, 2.0],
                gain: 0.0,
                flags: 0,
                yaw: [0.0, 0.0],
                pitch: [0.0, 0.0],
                distance: [0.0, 0.0],
            },
        ],
    }
}

#[test]
fn a_worker_prepares_the_payload_and_the_writer_reports_its_variant() {
    use crate::store::{Sink, key};
    use h1_store::{Built, Outcome};

    struct VariantSink {
        expected: Vec<u8>,
        calls: usize,
    }
    impl Sink for VariantSink {
        fn put(&mut self, built: &Built) -> crate::Result<Outcome> {
            self.calls += 1;
            assert_eq!(built.raws.len(), 1);
            assert_eq!(built.raws[0], self.expected);
            Ok(Outcome::Reused { variant: Some("123456789abc".into()) })
        }
    }

    let sound = sound(1, 1, 1);
    let converted = from_pcm(&sound, vec![vec![pcm(2, 44_100, 127)]]).unwrap();
    let expected = converted.sound.to_payload();
    let report = converted.report.clone();
    let key = key(FourCC(*b"snd!"), &sound.name).unwrap();
    let worker_key = key.clone();
    let prepared = std::thread::spawn(move || converted.prepare(worker_key).unwrap()).join().unwrap();
    let mut sink = VariantSink { expected, calls: 0 };
    let stored = prepared.store(&mut sink).unwrap();
    assert_eq!(sink.calls, 1);
    assert_eq!(stored.key, key);
    assert_eq!(stored.report, report);
    assert_eq!(stored.outcome, Outcome::Reused { variant: Some("123456789abc".into()) });
}

#[test]
fn a_planned_loop_uses_only_its_successfully_written_children() {
    use crate::store::MemorySink;
    use tags::repo::{Body, Value};

    let src = guardian_like();
    let paths: Vec<_> = src.sound_names().map(|n| n.rsplit('\\').next().unwrap()).collect();
    assert_eq!(paths, ["front", "rear", "quad_details", "broken"]);
    let mut sink = MemorySink::default();
    let stored = src.store(&mut sink, &|name| name.ends_with("front") || name.ends_with("quad_details")).unwrap();
    assert!(stored.lost.iter().any(|s| s.contains("rear")));
    assert!(stored.lost.iter().any(|s| s.contains("broken")));
    assert!(stored.sounds.is_empty() && stored.failed.is_empty());
    assert_eq!(sink.tags.len(), 1, "no repeat sound writes while writing the loop");
    let Body::Tree(tree) = &sink.tags[0].tag.body else { panic!("a looping sound is a tree") };
    let paths: Vec<_> = tree.nodes.iter().flat_map(|n| &n.fields).filter_map(|(_, value)| {
        if let Value::Ref(k) = value { Some(k.path.as_str()) } else { None }
    }).collect();
    assert_eq!(paths, [r"halo3\sound\levels\x\front", r"halo3\sound\levels\x\quad_details"]);
}

#[test]
fn a_looping_sound_keeps_its_tracks_speakers_and_distances() {
    let src = guardian_like();
    let (l, lost) = looping(&src, &|n| !n.ends_with("broken"));
    assert_eq!(
        l.flags, 48,
        "synchronize playback and tracks: the same bits"
    );
    assert_eq!(l.tracks.len(), 2);
    assert_eq!(l.tracks[0].output_effect, 1);
    assert_eq!(l.tracks[1].output_effect, 2);
    assert_eq!(l.tracks[0].flags, 8, "master surround sound track");
    // The detail whose sound did not convert is left out, named; the
    // other loses its stop-with-loop bit, named.
    assert_eq!(l.details.len(), 1);
    assert_eq!(l.details[0].flags, 4);
    assert!(lost.iter().any(|w| w.contains("broken")), "{lost:?}");
    assert!(
        lost.iter().any(|w| w.contains("detail flags 0x10")),
        "{lost:?}"
    );

    let ids: HashMap<String, TagId> = l
        .sound_names()
        .into_iter()
        .zip((0..).map(|k| TagId(0xe000_0000 + k)))
        .collect();
    let c = l.to_h2(&ids);
    assert_eq!(c.group, FourCC(*b"lsnd"));
    assert_eq!(u32_at(&c.root.bytes, 0), 48);
    assert_eq!(f32_at(&c.root.bytes, 0x0c), 0.9);
    assert_eq!(f32_at(&c.root.bytes, 0x10), 60.0);
    let tracks = c
        .root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count: 2, child } if f.offset == 0x1c => Some(child),
            _ => None,
        })
        .expect("two tracks at +0x1c");
    assert_eq!(f32_at(&tracks.bytes, 8), -18.0);
    assert_eq!(u32_at(&tracks.bytes, 0x3c), 1, "front speakers");
    assert_eq!(u32_at(&tracks.bytes, 0x58 + 0x3c), 2, "rear speakers");
}

#[test]
fn a_track_s_sound_that_did_not_convert_is_null_and_named() {
    let src = guardian_like();
    let (l, lost) = looping(&src, &|n| !n.ends_with("rear"));
    assert_eq!(l.tracks[1].sounds[1], None);
    assert!(lost.iter().any(|w| w.contains("rear")));
}

#[test]
fn a_sound_environment_is_halo_2_s_layout_little_endian() {
    let mut be = vec![0u8; 0x48];
    be[4..6].copy_from_slice(&7i16.to_be_bytes());
    be[8..12].copy_from_slice(&(-10.0f32).to_be_bytes());
    be[0x14..0x18].copy_from_slice(&1.49f32.to_be_bytes());
    be[0x34..0x38].copy_from_slice(&5000.0f32.to_be_bytes());
    let c = environment(&be).unwrap();
    assert_eq!(c.group, FourCC(*b"snde"));
    let b = &c.root.bytes;
    assert_eq!(b.len(), 0x48);
    assert_eq!(u16_at(b, 4), 7);
    assert_eq!(f32_at(b, 8), -10.0);
    assert_eq!(f32_at(b, 0x14), 1.49);
    assert_eq!(f32_at(b, 0x34), 5000.0);
    assert!(environment(&be[..0x40]).is_err());
}

// ---------------------------------------------------------------------------
// The owner's disc.

/// Guardian's acoustics palette: its two background looping sounds and two
/// sound environments.
const BACKGROUNDS: [&str; 2] = [
    "sound\\levels\\gaurdian\\gaurdian\\gaurdian",
    "sound\\levels\\gaurdian\\gaurdian_half_inside\\gaurdian_half_inside",
];
const ENVIRONMENTS: [&str; 2] = [
    "sound\\dsp_effects\\reverbs\\halo_3_presets\\cpaul_jungle4",
    "sound\\dsp_effects\\reverbs\\halo_3_presets\\jay_hallway",
];

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_half_rate_sounds_keep_source_samples_and_duration() {
    use crate::sounds::SoundSource;
    use crate::store::MemorySink;
    use h3_map::sound::Gestalt;

    let path = crate::tests::iso_path().expect("set H3_ISO");
    let mut sink = MemorySink::default();
    let mut total_frames = 0;
    for (stem, prefix, tags) in [
        (
            "020_base",
            r"sound\dialog\combat\arbiter\20_cry",
            &[
                ("dth", 8, 888),
                ("dth_fall", 5, 2153),
                ("dth_hdsht", 9, 981),
                ("dth_mjr", 4, 1056),
                ("dth_slnt", 9, 684),
            ][..],
        ),
        (
            "riverworld",
            r"sound\levels\riverworld",
            &[("bluebeacon_h3", 1, 3610)][..],
        ),
    ] {
        let mut set = h3_map::disc::open_set(
            || std::fs::File::open(&path).map(std::io::BufReader::new),
            stem,
        )
        .unwrap();
        let play = set.main.play().unwrap();
        let zone = set.main.zone().unwrap();
        let gestalt = Gestalt::read(&mut set.main).unwrap();
        for &(leaf, count, longest_ms) in tags {
            let name = format!(r"{prefix}\{leaf}");
            let id = set
                .main
                .find_tag(&name, h3_map::FourCc::new("snd!").unwrap())
                .unwrap();
            let src = SoundSource::read(&mut set, &zone, &play, &gestalt, id).unwrap();
            let report = src.convert().unwrap().store(&mut sink).unwrap().report;
            assert_eq!(report.rates, (22_050, 22_050), "{name}");
            assert_eq!(report.permutations.len(), count, "{name}");
            assert_eq!(report.longest_ms(), longest_ms, "{name}");
            assert!(report.notes.is_empty(), "{name}");
            for p in report.permutations {
                assert_eq!(p.channels, (1, 1), "{name}");
                assert_eq!(p.frames, p.sample_size as usize, "{name}");
                assert_eq!(p.padded, 0, "{name}");
                total_frames += p.frames;
            }
        }
    }
    assert_eq!(total_frames, 584_448);
}

/// Guardian's two background sounds and every sound they name convert and
/// store; the loops are stereo 44.1 kHz in whole ADPCM blocks with no
/// padding. Sizes, durations and notes are printed.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_background_sounds_convert() {
    use crate::sounds::{environment_to_store, looping_to_store};
    use crate::store::{Ctx, MemorySink};
    use h3_map::FourCc;
    use h3_map::bitmap::Pages;
    use h3_map::sound::Gestalt;

    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "guardian",
    )
    .unwrap();
    let play = set.main.play().unwrap();
    let zone = set.main.zone().unwrap();
    let gestalt = Gestalt::read(&mut set.main).unwrap();
    let mut sink = MemorySink::default();
    let mut pages = Pages::default();
    let mut done = HashMap::new();
    let mut paths: Vec<String> = Vec::new();
    let mut ctx = Ctx {
        sink: &mut sink,
        set: &mut set,
        play: &play,
        zone: &zone,
        pages: &mut pages,
    };
    for name in BACKGROUNDS {
        let id = ctx
            .set
            .main
            .find_tag(name, FourCc::new("lsnd").unwrap())
            .unwrap();
        let out = looping_to_store(&mut ctx, &gestalt, id, &mut done).unwrap();
        assert!(out.failed.is_empty(), "{name}: {:?}", out.failed);
        paths.push(out.key.as_ref().expect("stored").path.clone());
        paths.extend(out.sounds.iter().map(|s| s.key.path.clone()));
        eprintln!("{name}: lost {:?}", out.lost);
        for s in &out.sounds {
            let r = &s.report;
            eprintln!(
                "  {}: {} perms, {} bytes, longest {} ms, rates {:?}, notes {:?}",
                r.name,
                r.permutations.len(),
                r.bytes(),
                r.longest_ms(),
                r.rates,
                r.notes
            );
            if r.name.ends_with("\\loop") {
                assert_eq!(r.rates, (44_100, 44_100), "{}", r.name);
                for p in &r.permutations {
                    assert_eq!(p.channels, (2, 2), "{} {}", r.name, p.name);
                    assert_eq!(p.frames % 64, 0, "{} {}", r.name, p.name);
                    assert_eq!(p.padded, 0, "{} {}", r.name, p.name);
                    eprintln!(
                        "    {}: {} frames ({} source samples)",
                        p.name, p.frames, p.sample_size
                    );
                }
            }
        }
    }
    for name in ENVIRONMENTS {
        let id = ctx
            .set
            .main
            .find_tag(name, FourCc::new("snde").unwrap())
            .unwrap();
        paths.push(environment_to_store(&mut ctx, id).unwrap().0.path);
    }
    assert_eq!(sink.tags.len(), paths.len());
    for want in [
        "gaurdian\\gaurdian\\front_speakers\\loop",
        "gaurdian_half_inside\\gaurdian_half_inside",
        "jay_hallway",
    ] {
        assert!(
            paths.iter().any(|p| p.contains(want)),
            "{want} in {paths:?}"
        );
    }
}

#[test]
fn six_channels_downmix_to_stereo_without_clipping() {
    // L R C LFE Ls Rs: the centre and rear join their side at 0.707; the
    // LFE is dropped; full scale on every channel stays inside [-1, 1].
    let (ch, out) = mix_down(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0], 6).unwrap();
    assert_eq!(ch, 2);
    assert!((out[0] - out[1]).abs() < 1e-6 && out[0] > 0.29 && out[0] < 0.30, "{out:?}");
    let (_, left) = mix_down(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0], 6).unwrap();
    assert!(left[0] > 0.0 && left[1] == 0.0);
    let (_, lfe) = mix_down(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0], 6).unwrap();
    assert_eq!(lfe, [0.0, 0.0]);
    let (_, full) = mix_down(&[1.0; 6], 6).unwrap();
    assert!(full.iter().all(|s| (s - 1.0).abs() < 1e-5), "{full:?}");
}
