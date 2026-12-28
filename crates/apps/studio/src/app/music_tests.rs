use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use super::super::fx::Bytes;

fn piece(name: &str) -> usize {
    piece_index(name).expect("piece")
}

fn timing(flags: u32, lengths: &[(&str, f64)]) -> Timing {
    let mut t = Timing {
        flags,
        crossfade: 0.5,
        fade_out: 0.25,
        lengths: [None; Segment::COUNT],
    };
    for (name, ms) in lengths {
        t.lengths[piece(name)] = Some(*ms);
    }
    t
}

/// `(piece name, start, overlay)` of each span.
fn shape(spans: &[Span]) -> Vec<(&'static str, f64, bool)> {
    spans
        .iter()
        .map(|s| (PIECES[s.piece].name, s.start_ms, s.overlay))
        .collect()
}

#[test]
fn pieces_follow_the_engines_segment_order() {
    let offsets: Vec<u32> = PIECES.iter().map(|p| p.offset).collect();
    assert_eq!(offsets, [0x14, 0x1c, 0x24, 0x40, 0x2c, 0x48, 0x34]);
    assert!(is_loop_piece(piece("loop")) && is_loop_piece(piece("alt_loop")));
    assert!(!is_loop_piece(piece("in")) && !is_loop_piece(piece("out")));
}

#[test]
fn a_track_plays_in_then_loops_until_the_stop_fades_it_and_plays_the_out() {
    let t = timing(0, &[("in", 1000.0), ("loop", 2000.0), ("out", 500.0)]);
    let plan = Plan { alternate_at_ms: None, stop_at_ms: 6000.0 };
    let spans = schedule(&[t], &plan).unwrap();
    assert_eq!(
        shape(&spans),
        [
            ("in", 0.0, false),
            ("loop", 1000.0, false),
            ("loop", 3000.0, false),
            ("loop", 5000.0, false),
            ("out", 6000.0, false),
        ]
    );
    // The loop still sounding at the stop fades over the track's fade out.
    assert_eq!(spans[3].fade, Some((6000.0, 250.0)));
    assert_eq!(spans[3].end_ms(), 6250.0);
    assert_eq!(spans[1].fade, None);
}

#[test]
fn an_in_laid_over_the_loop_starts_with_it() {
    let t = timing(1, &[("in", 1500.0), ("loop", 1000.0)]);
    let spans = schedule(&[t], &Plan { alternate_at_ms: None, stop_at_ms: 2500.0 }).unwrap();
    assert_eq!(
        shape(&spans),
        [("in", 0.0, true), ("loop", 0.0, false), ("loop", 1000.0, false), ("loop", 2000.0, false)]
    );
}

#[test]
fn the_alternate_crossfades_through_its_transition_and_stops_on_the_alt_out() {
    let t = timing(
        4,
        &[("loop", 1000.0), ("out", 200.0), ("alt_trans_in", 300.0), ("alt_loop", 1000.0), ("alt_out", 400.0)],
    );
    let plan = Plan { alternate_at_ms: Some(2500.0), stop_at_ms: 5000.0 };
    let spans = schedule(&[t], &plan).unwrap();
    assert_eq!(
        shape(&spans),
        [
            ("loop", 0.0, false),
            ("loop", 1000.0, false),
            ("loop", 2000.0, false),
            ("alt_trans_in", 2500.0, true),
            ("alt_loop", 2500.0, false),
            ("alt_loop", 3500.0, false),
            ("alt_loop", 4500.0, false),
            ("alt_out", 5000.0, false),
        ]
    );
    // Flag bit 2: the old loop fades over the track's crossfade.
    assert_eq!(spans[2].fade, Some((2500.0, 500.0)));
    assert_eq!(spans[6].fade, Some((5000.0, 250.0)));
}

#[test]
fn without_the_crossfade_bit_the_old_loop_plays_out() {
    let t = timing(0, &[("loop", 1000.0), ("alt_trans_in", 300.0), ("alt_loop", 1000.0)]);
    let plan = Plan { alternate_at_ms: Some(500.0), stop_at_ms: 1500.0 };
    let spans = schedule(&[t], &plan).unwrap();
    assert_eq!(
        shape(&spans),
        [("loop", 0.0, false), ("alt_trans_in", 500.0, false), ("alt_loop", 800.0, false)]
    );
    assert_eq!(spans[0].fade, None);
    // No alt out and no bit 4: the normal out, which this track has none of.
    assert!(spans.iter().all(|s| s.piece != piece("out")));
}

#[test]
fn the_plan_is_checked() {
    let t = timing(0, &[("loop", 1000.0)]);
    assert!(schedule(&[t], &Plan { alternate_at_ms: None, stop_at_ms: -1.0 }).is_err());
    assert!(schedule(&[t], &Plan { alternate_at_ms: None, stop_at_ms: MAX_PLAN_MS + 1.0 }).is_err());
    assert!(schedule(&[t; 4], &Plan::default()).unwrap_err().contains("3 at most"));
    let tiny = timing(0, &[("loop", 0.0)]);
    assert!(schedule(&[tiny], &Plan { alternate_at_ms: None, stop_at_ms: MAX_PLAN_MS }).is_err());
}

#[test]
fn the_mix_adds_spans_with_gain_and_fades() {
    let rate = 1000;
    let ones: Stereo = vec![1.0f32; 20].into();
    let spans = [
        Span { track: 0, piece: 1, start_ms: 0.0, length_ms: 10.0, overlay: false, fade: None },
        Span { track: 1, piece: 1, start_ms: 5.0, length_ms: 10.0, overlay: false, fade: Some((10.0, 4.0)) },
    ];
    let out = mix(&spans, &|_t: usize, _p: usize| Some(ones.clone()), &[0.5, 1.0], rate);
    assert_eq!(out.len(), 14 * 2);
    assert_eq!(out[0], 0.5);
    // Both at frame 6.
    assert_eq!(out[6 * 2], 1.5);
    // Track 1 fades from frame 10 over 4 frames.
    assert_eq!(out[10 * 2], 1.0);
    assert_eq!(out[12 * 2 + 1], 0.5);
    // A muted track adds nothing.
    let quiet = mix(&spans, &|_t: usize, _p: usize| Some(ones.clone()), &[0.0, 0.0], rate);
    assert!(quiet.iter().all(|&v| v == 0.0));
}

#[test]
fn solo_mutes_the_other_tracks() {
    let track = |index, gain_db| Track {
        index,
        name: String::new(),
        flags: 0,
        gain_db,
        fade_in: 0.0,
        fade_out: 0.0,
        crossfade: 0.0,
        alt_fade_out: 0.0,
        pieces: [TagId::NULL; Segment::COUNT],
    };
    let tracks = [track(0, 0.0), track(1, -6.0), track(2, 0.0)];
    let g = track_gains(&tracks, &[false, false, true], &[]);
    assert_eq!(g[0], 1.0);
    assert!((g[1] - 0.501).abs() < 0.01);
    assert_eq!(g[2], 0.0);
    let g = track_gains(&tracks, &[], &[false, true, false]);
    assert_eq!((g[0], g[2]), (0.0, 0.0));
    assert!(g[1] > 0.0);
}

fn swap(looping: bool, snap: bool) -> Swap {
    Swap {
        file: PathBuf::from("beat.wav"),
        wave: Arc::new(Wave { channels: 1, rate: 1000, pcm: vec![100; 4000] }),
        start_ms: 480.0,
        end_ms: Some(3100.0),
        crossfade_ms: 200.0,
        snap,
        tempo: Some(Tempo { bpm: 120.0, beat_ms: 500.0, offset_ms: 0.0, confidence: 0.9 }),
        looping,
    }
}

#[test]
fn a_swap_snaps_to_the_beat_and_crossfades_only_a_loop() {
    let s = swap(true, true);
    assert_eq!(s.bounds(), (500.0, 3000.0));
    assert_eq!(
        s.edits(),
        [
            Edit::Trim { start_ms: 500.0, end_ms: Some(3000.0) },
            Edit::LoopCrossfade { ms: 200.0 },
        ]
    );
    let s = swap(false, false);
    assert_eq!(s.bounds(), (480.0, 3100.0));
    assert_eq!(s.edits(), [Edit::Trim { start_ms: 480.0, end_ms: Some(3100.0) }]);
    assert_eq!(s.rendered().unwrap().frames(), 2620);
}

/// Invented tag bytes: a looping sound at `0x1000` with one track and one
/// detail, both blocks in the same buffer.
struct Invented {
    base: u32,
    bytes: Vec<u8>,
}

impl Bytes for Invented {
    fn bytes(&self, at: u32, n: u32) -> Option<Vec<u8>> {
        let from = at.checked_sub(self.base)? as usize;
        self.bytes.get(from..from + n as usize).map(<[u8]>::to_vec)
    }
    fn string(&self, id: u32) -> Option<String> {
        (id == 7).then(|| "drums".to_owned())
    }
}

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn a_looping_sound_reads_from_invented_bytes() {
    let base = 0x1000;
    let mut b = vec![0u8; 0x200];
    put(&mut b, 0, 3);
    // Tracks: one at 0x1040; details: one at 0x10a0.
    put(&mut b, 0x1c, 1);
    put(&mut b, 0x20, base + 0x40);
    put(&mut b, 0x24, 1);
    put(&mut b, 0x28, base + 0xa0);
    let t = 0x40;
    put(&mut b, t, 7);
    put(&mut b, t + 4, 5);
    put(&mut b, t + 8, (-3.0f32).to_bits());
    put(&mut b, t + 0x10, 1.5f32.to_bits());
    put(&mut b, t + 0x50, 0.75f32.to_bits());
    for (i, p) in PIECES.iter().enumerate() {
        put(&mut b, t + p.offset as usize, u32::from_le_bytes(*b"!dns"));
        put(&mut b, t + p.offset as usize + 4, 0xe000_0010 + i as u32);
    }
    let d = 0xa0;
    put(&mut b, d + 8, 0xe000_0020);
    put(&mut b, d + 0xc, 2.0f32.to_bits());
    put(&mut b, d + 0x10, 4.0f32.to_bits());
    let l = read_at(&Invented { base, bytes: b }, base);
    assert_eq!(l.flags, 3);
    assert_eq!(l.tracks.len(), 1);
    let t = &l.tracks[0];
    assert_eq!((t.name.as_str(), t.flags, t.gain_db, t.fade_out, t.crossfade), ("drums", 5, -3.0, 1.5, 0.75));
    assert_eq!(t.pieces[piece("loop")], TagId(0xe000_0011));
    assert_eq!(t.pieces[piece("alt_out")], TagId(0xe000_0016));
    assert_eq!(l.details.len(), 1);
    assert_eq!(l.details[0].period, [2.0, 4.0]);
}

#[test]
fn a_block_past_the_tag_reads_as_empty() {
    let base = 0x1000;
    let mut b = vec![0u8; 0x40];
    put(&mut b, 0x1c, 9);
    put(&mut b, 0x20, base + 0x30);
    let l = read_at(&Invented { base, bytes: b }, base);
    assert!(l.tracks.is_empty());
}
