use super::*;
use crate::events::TableEvent;
use crate::instances::{Flat, Permutation, PitchRange, Playback, Scale, SoundTag, TagTable};
use crate::owners::{NullOwners, Reason};

const LOOP_TAG: TagIndex = TagIndex(0xe200_0001);
const IN: TagIndex = TagIndex(0xe100_0010);
const LOOP: TagIndex = TagIndex(0xe100_0011);
const OUT: TagIndex = TagIndex(0xe100_0012);
const ALT_IN: TagIndex = TagIndex(0xe100_0013);
const ALT_LOOP: TagIndex = TagIndex(0xe100_0014);
const DETAIL: TagIndex = TagIndex(0xe100_0015);

/// Each sound one range of one permutation: in, out and detail 100 ms
/// (3 ticks), the loops 200 ms (6 ticks).
fn tags(flags: u32, tracks: usize, details: Vec<DetailTag>) -> TagTable {
    let mut t = TagTable::default();
    for (i, (tag, ms)) in [(IN, 100), (LOOP, 200), (OUT, 100), (ALT_IN, 100), (ALT_LOOP, 200), (DETAIL, 100)]
        .into_iter()
        .enumerate()
    {
        t.sounds.insert(
            tag,
            SoundTag {
                playback: Playback { gain: 0.0, gain_range: 0.0, pitch: [0, 0] },
                first_range: i as i16,
                range_count: 1,
                promotion: 0xff,
                ..SoundTag::default()
            },
        );
        t.ranges.push(PitchRange { natural: [-1, 1], playable: [-1, 1], first_permutation: i as i16, count: 1 });
        t.permutations.push(Permutation { skip: 0, length_ms: Some(ms) });
    }
    t.scales.push(Scale { pitch: [0, 0] });
    let mut segments = [None; Segment::COUNT];
    segments[Segment::IN.0 as usize] = Some(IN);
    segments[Segment::LOOP.0 as usize] = Some(LOOP);
    segments[Segment::OUT.0 as usize] = Some(OUT);
    segments[Segment::ALT_TRANS_IN.0 as usize] = Some(ALT_IN);
    segments[Segment::ALT_LOOP.0 as usize] = Some(ALT_LOOP);
    let track = TrackTag { flags, segments, gain: 0.0, fade_in: 0.1, crossfade: 0.2, fade_out: 0.1 };
    t.loops.insert(LOOP_TAG, LoopTag { tracks: vec![track; tracks], details });
    t
}

fn tags_of(s: &Sounds, h: Handle) -> Vec<TagIndex> {
    let l = s.loops().get(h).unwrap();
    l.tracks[0].members.iter().map(|m| s.get(*m).unwrap().tag).collect()
}

fn primary_tag(s: &Sounds, h: Handle, track: usize) -> Option<TagIndex> {
    let p = s.loops().get(h).unwrap().tracks[track].primary?;
    Some(s.get(p).unwrap().tag)
}

/// One sound phase: loops first, then the table.
fn tick(s: &mut Sounds, rng: &mut Rng, t: &TagTable, tick: u32) -> Vec<TableEvent> {
    s.step_loops(rng, t, &Flat(0.0), tick);
    s.step(tick, &mut NullOwners)
}

#[test]
fn a_loop_plays_in_then_loop_then_out() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    assert_eq!(primary_tag(&s, h, 0), Some(IN));
    assert_eq!(s.loops().get(h).unwrap().tracks[0].current, Segment::IN);
    tick(&mut s, &mut rng, &t, 2);
    assert_eq!(primary_tag(&s, h, 0), Some(IN));
    // The in's end tick moves the track to the loop, and the in ends.
    tick(&mut s, &mut rng, &t, 3);
    assert_eq!(primary_tag(&s, h, 0), Some(LOOP));
    assert_eq!(tags_of(&s, h), [LOOP]);
    // The loop repeats on its own end tick.
    let first = s.loops().get(h).unwrap().tracks[0].primary;
    tick(&mut s, &mut rng, &t, 9);
    let again = s.loops().get(h).unwrap().tracks[0].primary;
    assert_ne!(first, again);
    assert_eq!(primary_tag(&s, h, 0), Some(LOOP));
    // The stop plays the out and fades the loop; the loop is freed after.
    assert!(s.loop_stop(&mut rng, &t, &Flat(0.0), h, 10, &mut NullOwners));
    assert_eq!(primary_tag(&s, h, 0), Some(OUT));
    assert_eq!(s.loops().get(h).unwrap().tracks[0].current, Segment::OUT);
    for n in 10..=13 {
        tick(&mut s, &mut rng, &t, n);
    }
    tick(&mut s, &mut rng, &t, 14);
    assert!(s.loops().get(h).is_none());
    assert!(s.instances().is_empty());
}

/// A track's gain (`+8`, dB) is the gain of every sound it holds, added to
/// the sound's own: Halo 3's `gaurdian` loops (-18 dB, -6 dB) play 18 and
/// 6 dB under their samples, not at them.
#[test]
fn a_tracks_gain_is_the_gain_of_its_sounds() {
    let mut t = tags(0, 1, vec![]);
    t.loops.get_mut(&LOOP_TAG).unwrap().tracks[0].gain = -18.0;
    for tag in [IN, LOOP] {
        t.sounds.get_mut(&tag).unwrap().playback = Playback {
            gain: -24.0, gain_range: 8.0, pitch: [-90, 130],
        };
    }
    let mut s = Sounds::new();
    let mut rng = Rng::new(6);
    let first_draw = Rng::new(6).next_u32();
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let played = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(played).unwrap().gain, -18.0, "the in");
    assert_eq!(s.get(played).unwrap().pitch, -90.0);
    assert_eq!(s.get(played).unwrap().seed, first_draw, "one pitch draw and no impulse gain draw");
    tick(&mut s, &mut rng, &t, 3);
    let played = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(played).unwrap().tag, LOOP);
    assert_eq!(s.get(played).unwrap().gain, -18.0, "the loop");
}

#[test]
fn a_track_below_the_floor_stays_alive_and_selects_at_the_refreshed_scale() {
    let mut t = tags(0, 1, vec![]);
    let low = t.sounds[&LOOP].first_range as usize;
    let high = t.ranges.len();
    let high_permutation = t.permutations.len();
    t.sounds.get_mut(&LOOP).unwrap().first_range = high as i16;
    t.sounds.get_mut(&LOOP).unwrap().range_count = 2;
    let low_range = t.ranges[low];
    t.ranges.extend([
        low_range,
        PitchRange {
            natural: [500, 700], playable: [500, 700],
            first_permutation: high_permutation as i16, count: 1,
        },
    ]);
    t.permutations.push(Permutation { skip: 0, length_ms: Some(200) });
    t.scales[0].pitch = [0, 600];
    let mut s = Sounds::new();
    let mut rng = Rng::new(6);
    let quiet = Flat(-70.0);
    let h = s.loop_start(&mut rng, &t, &quiet, LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let intro = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.admit(&mut rng, &t, Request { level: quiet.0, ..Request::new(OUT) }, 0),
        Err(crate::instances::Rejected::Silent));
    s.step_loops(&mut rng, &t, &quiet, 3);
    s.step(3, &mut NullOwners);
    let idle = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert!(!s.live(intro));
    assert_eq!(s.get(idle).unwrap().selection.range, 0);

    let mut revved = SourceParams::default();
    revved.0[1] = 1.0f32.to_bits();
    assert!(s.loop_set_source(h, revved));
    assert_eq!(s.sources(), [(idle, revved)], "the current voice sees the update");
    s.step_loops(&mut rng, &t, &Flat(0.0), 9);
    let events = s.step(9, &mut NullOwners);
    let rev = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(rev).unwrap().selection.range, 1);
    assert!(events.iter().any(|e| matches!(e, TableEvent::Started { handle, follows: Some(previous), .. }
        if *handle == rev && *previous == idle)));
    assert!(!s.live(idle));
}

#[test]
fn overlapping_engine_ranges_repeat_on_their_own_streams_and_follow_scale() {
    let mut t = tags(0, 1, vec![]);
    let track = &mut t.loops.get_mut(&LOOP_TAG).unwrap().tracks[0];
    track.segments[usize::from(Segment::IN.0)] = None;
    track.gain = -6.0;
    let first = t.ranges.len() as i16;
    let first_perm = t.permutations.len() as i16;
    let sound = t.sounds.get_mut(&LOOP).unwrap();
    sound.first_range = first;
    sound.range_count = 2;
    sound.scale = 1;
    t.scales.push(Scale { pitch: [0, 1200] });
    t.ranges.extend([
        PitchRange { natural: [0, 900], playable: [0, 300], first_permutation: first_perm, count: 1 },
        PitchRange { natural: [300, 1200], playable: [900, 1200], first_permutation: first_perm + 1, count: 1 },
    ]);
    t.range_pitches.insert(first as u16 + 1, 600);
    t.permutations.extend([Permutation { skip: 0, length_ms: Some(200) }; 2]);
    t.loop_playback.insert(LOOP, LoopPlayback { scale_rate: 0.0, blend_pitch_ranges: true });

    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let low = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(low).unwrap().gain, -6.0);
    assert_eq!(s.get(low).unwrap().end, Some(6));

    let mut rev = SourceParams::default();
    rev.0[1] = 0.5f32.to_bits();
    assert!(s.loop_set_source(h, rev));
    tick(&mut s, &mut rng, &t, 1);
    let members = &s.loops().get(h).unwrap().tracks[0].members;
    assert_eq!(members.len(), 2);
    assert_eq!(members[0], low);
    let high = members[1];
    let floor = 10.0f32.powf(-64.0 / 20.0);
    let half_power_db = 20.0 * (floor + (1.0 - floor) * 0.5f32.sqrt()).log10();
    for (range, (handle, end)) in [(low, 5), (high, 7)].into_iter().enumerate() {
        let voice = s.get(handle).unwrap();
        assert_eq!(voice.selection.range, range as i8);
        assert!((voice.gain - (-6.0 + half_power_db)).abs() < 1e-4);
        assert_eq!(voice.end, Some(end));
    }

    let events = tick(&mut s, &mut rng, &t, 5);
    let seams: Vec<_> = events.iter().filter_map(|event| match event {
        TableEvent::Started { selection, follows: Some(previous), .. } => Some((selection.range, *previous)),
        _ => None,
    }).collect();
    assert_eq!(seams, [(0, low)]);
    assert!(!s.live(low));
    assert!(s.live(high));

    rev.0[1] = 1.0f32.to_bits();
    assert!(s.loop_set_source(h, rev));
    tick(&mut s, &mut rng, &t, 6);
    let members = &s.loops().get(h).unwrap().tracks[0].members;
    assert_eq!(members.len(), 1);
    let voice = s.get(members[0]).unwrap();
    assert_eq!(voice.selection.range, 1);
    assert_eq!(voice.gain, -6.0);
    let events = tick(&mut s, &mut rng, &t, 7);
    assert!(events.iter().any(|e| matches!(e, TableEvent::Started { selection, follows: Some(previous), .. }
        if selection.range == 1 && *previous == high)));
    assert!(!s.live(high));
}

#[test]
fn a_rev_changes_the_remaining_track_duration_and_the_repeat_uses_the_new_rate() {
    let mut t = tags(0, 1, vec![]);
    t.loops.get_mut(&LOOP_TAG).unwrap().tracks[0].segments[usize::from(Segment::IN.0)] = None;
    t.scales[0].pitch = [0, 1200];
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let first = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(first).unwrap().end, Some(6));

    let mut rev = SourceParams::default();
    rev.0[1] = 1.0f32.to_bits();
    s.loop_set_source(h, rev);
    tick(&mut s, &mut rng, &t, 2);
    // Two ticks at 1x, then the remaining four nominal ticks at 2x.
    assert_eq!(s.get(first).unwrap().end, Some(4));
    let events = tick(&mut s, &mut rng, &t, 4);
    let repeat = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(repeat).unwrap().end, Some(7), "a full segment at 2x takes three ticks");
    assert!(events.iter().any(|e| matches!(e, TableEvent::Started { handle, follows: Some(previous), .. }
        if *handle == repeat && *previous == first)));
    assert!(!s.live(first));
}

#[test]
fn the_engine_stays_audible_through_all_four_ranges_in_both_directions() {
    // Both Old Mombasa Warthog tracks put the highest range first.
    // Use short synthetic durations so repeats also land in the overlaps.
    let mut t = tags(0, 1, vec![]);
    t.loops.get_mut(&LOOP_TAG).unwrap().tracks[0].segments[Segment::IN.0 as usize] = None;
    let first = t.ranges.len() as i16;
    let sound = t.sounds.get_mut(&LOOP).unwrap();
    sound.first_range = first;
    sound.range_count = 4;
    sound.scale = 1;
    t.scales.push(Scale { pitch: [0, 1400] });
    t.loop_playback.insert(LOOP, LoopPlayback { scale_rate: 3.0 / 7.0, blend_pitch_ranges: true });
    for (pitch, natural, playable) in [
        (1200, [868, 1400], [1068, 1400]),
        (165, [0, 265], [0, 65]),
        (386, [65, 802], [265, 602]),
        (968, [602, 1068], [802, 868]),
    ] {
        t.range_pitches.insert(t.ranges.len() as u16, pitch);
        let first_permutation = t.permutations.len() as i16;
        t.ranges.push(PitchRange { natural, playable, first_permutation, count: 1 });
        t.permutations.push(Permutation { skip: 0, length_ms: Some(200) });
    }

    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let mut source = SourceParams::default();
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, source, false, 0).unwrap();
    for (start, target) in [(0, 1.0f32), (75, 0.0)] {
        source.0[1] = target.to_bits();
        assert!(s.loop_set_source(h, source));
        let mut seen = [false; 4];
        for step in 1..=75 {
            let at = start + step;
            tick(&mut s, &mut rng, &t, at);
            let loop_state = s.loops().get(h).unwrap();
            let scale = loop_state.track_source(0).scale();
            let change = (step as f32 / 70.0).min(1.0);
            let expected = if start == 0 { change } else { 1.0 - change };
            assert!((scale - expected).abs() < 0.00001, "tick {at} scale {scale}");
            let members = &loop_state.tracks[0].members;
            let mut power = 0.0;
            for &member in members {
                let v = s.get(member).unwrap();
                seen[v.selection.range as usize] = true;
                power += 10.0f32.powf(v.gain / 10.0);
            }
            assert!((0.99..1.01).contains(&power), "tick {at} power {power}");
        }
        assert_eq!(seen, [true; 4]);
    }
}

#[test]
fn track_scale_slew_and_timing_survive_restore() {
    let mut t = tags(0, 1, vec![]);
    t.loops.get_mut(&LOOP_TAG).unwrap().tracks[0].segments[usize::from(Segment::IN.0)] = None;
    t.scales[0].pitch = [0, 1200];
    t.loop_playback.insert(LOOP, LoopPlayback { scale_rate: 0.75, blend_pitch_ranges: false });
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let mut rev = SourceParams::default();
    rev.0[1] = 1.0f32.to_bits();
    s.loop_set_source(h, rev);
    tick(&mut s, &mut rng, &t, 2);
    assert_eq!(s.loops().get(h).unwrap().source.scale(), 1.0);
    assert!((s.sources()[0].1.scale() - 0.05).abs() < 1e-6);
    let saved = s.encode();
    let mut restored = Sounds::decode(Sounds::VERSION, &saved).unwrap();
    assert_eq!(restored.encode(), saved);
    let mut restored_rng = Rng::new(rng.state());
    let mut idle = SourceParams::default();
    idle.0[1] = 0.02f32.to_bits();
    s.loop_set_source(h, idle);
    restored.loop_set_source(h, idle);
    let original_events = tick(&mut s, &mut rng, &t, 3);
    let restored_events = tick(&mut restored, &mut restored_rng, &t, 3);
    assert!((s.sources()[0].1.scale() - 0.025).abs() < 1e-6);
    assert_eq!(s.encode(), restored.encode());
    assert_eq!(original_events, restored_events);
    tick(&mut restored, &mut restored_rng, &t, 4);
    assert_eq!(restored.sources()[0].1.scale(), idle.scale());
}

#[test]
fn a_refreshed_track_recovers_from_a_full_pool_at_the_intro_boundary() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(3);
    for _ in 1..crate::instances::CAPACITY {
        s.admit(&mut rng, &t, Request::new(LOOP), 0).unwrap();
    }
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let intro = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    tick(&mut s, &mut rng, &t, 3);
    assert_eq!(s.counters().rejected_full, 1);
    assert!(!s.live(intro));
    assert!(s.loops().get(h).unwrap().tracks[0].primary.is_none());

    assert!(s.loop_set_alternate(&mut rng, &t, &Flat(0.0), h, false, 4, &mut NullOwners));
    let recovered = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(recovered).unwrap().tag, LOOP, "the intro has already played");
    // The filler sounds expire on tick 6. Run every intervening phase
    // so the repeat on tick 10 can take one of their freed slots.
    for at in 5..=10 {
        tick(&mut s, &mut rng, &t, at);
    }
    assert_eq!(s.counters().rejected_full, 1);
    let repeated = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_ne!(repeated, recovered);
    assert_eq!(s.get(repeated).unwrap().tag, LOOP);
}

#[test]
fn an_alternate_without_crossfade_waits_for_the_playing_segments_boundary() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(3);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    tick(&mut s, &mut rng, &t, 3);
    let normal = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert!(s.loop_set_alternate(&mut rng, &t, &Flat(0.0), h, true, 4, &mut NullOwners));
    assert_eq!(tags_of(&s, h), [LOOP]);
    assert_eq!(s.loops().get(h).unwrap().tracks[0].primary, Some(normal));
    let events = tick(&mut s, &mut rng, &t, 9);
    assert_eq!(tags_of(&s, h), [ALT_IN]);
    assert!(events.iter().any(|e| matches!(e, TableEvent::Started { tag: ALT_IN, follows: Some(previous), .. }
        if *previous == normal)));
    tick(&mut s, &mut rng, &t, 12);
    assert_eq!(tags_of(&s, h), [ALT_LOOP]);
}

#[test]
fn a_normal_only_track_keeps_repeating_when_its_loop_asks_for_alternate() {
    let mut t = tags(0, 2, vec![]);
    let normal = &mut t.loops.get_mut(&LOOP_TAG).unwrap().tracks[1];
    normal.segments[usize::from(Segment::ALT_TRANS_IN.0)] = None;
    normal.segments[usize::from(Segment::ALT_LOOP.0)] = None;
    let mut s = Sounds::new();
    let mut rng = Rng::new(3);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), true, 0).unwrap();
    for now in [3, 6, 9, 12, 15] {
        tick(&mut s, &mut rng, &t, now);
        assert_eq!(primary_tag(&s, h, 1), Some(LOOP));
    }
    assert_eq!(primary_tag(&s, h, 0), Some(ALT_LOOP));
}

#[test]
fn an_overlay_in_plays_on_top_of_the_loop() {
    let t = tags(1, 1, vec![]);
    let mut s = Sounds::new();
    let h = s.loop_start(&mut Rng::new(2), &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    assert_eq!(tags_of(&s, h), [IN, LOOP]);
    assert_eq!(primary_tag(&s, h, 0), Some(LOOP));
}

#[test]
fn the_alternate_swaps_segments_with_overlap() {
    // Flag bit 2: the alternate transitions are overlays and the swap crossfades.
    let t = tags(4, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(3);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    tick(&mut s, &mut rng, &t, 3);
    let old = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert!(s.loop_set_alternate(&mut rng, &t, &Flat(0.0), h, true, 4, &mut NullOwners));
    // The transition plays on top of the alternate loop, while the old loop
    // fades over the crossfade (0.2 s: 6 ticks).
    assert_eq!(tags_of(&s, h), [LOOP, ALT_IN, ALT_LOOP]);
    assert_eq!(primary_tag(&s, h, 0), Some(ALT_LOOP));
    assert_eq!(s.loops().get(h).unwrap().tracks[0].current, Segment::ALT_LOOP);
    assert_eq!(s.get(old).unwrap().phase, Phase::Fading { since: 4, until: 10 });
    // Asking again for the sequence it plays does nothing.
    let before = s.instances().len();
    assert!(s.loop_set_alternate(&mut rng, &t, &Flat(0.0), h, true, 5, &mut NullOwners));
    assert_eq!(s.instances().len(), before);
}

#[test]
fn a_detail_sound_starts_on_its_drawn_deadline() {
    let detail = DetailTag { tag: DETAIL, interval: [1.0, 1.0], flags: 0 };
    let t = tags(0, 1, vec![detail]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(4);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    // One second from the clock at the start.
    assert_eq!(s.loops().get(h).unwrap().details, [1000]);
    let playing = |s: &Sounds| s.instances().iter().filter(|(_, i)| i.tag == DETAIL).count();
    tick(&mut s, &mut rng, &t, 30);
    assert_eq!(playing(&s), 0, "the clock at tick 30 is 1000 ms: not after the deadline");
    tick(&mut s, &mut rng, &t, 31);
    assert_eq!(playing(&s), 1);
    assert_eq!(s.loops().get(h).unwrap().details, [clock_ms(31) + 1000]);
    // A detail gated to the alternate does not play outside it.
    let gated = tags(0, 1, vec![DetailTag { flags: 2, ..detail }]);
    let mut s = Sounds::new();
    s.loop_start(&mut rng, &gated, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    tick(&mut s, &mut rng, &gated, 40);
    assert_eq!(playing(&s), 0);
}

#[test]
fn the_deadline_draw_is_retail_formula() {
    let mut rng = Rng::new(0x1234_5678);
    let mut probe = Rng::new(0x1234_5678);
    let r = f64::from(probe.next_u32() >> 16) * f64::from(f32::from_bits(crate::instances::DRAW_SCALE));
    let expected = ((0.5 + (2.0 - 0.5) * r) * 1000.0 + 250.0) as i32;
    assert_eq!(detail_deadline(&mut rng, [0.5, 2.0], 250), expected);
    assert_eq!(rng.state(), probe.state());
}

#[test]
fn a_stopped_loop_fades_every_track_instance() {
    let mut t = tags(1, 2, vec![]);
    for track in &mut t.loops.get_mut(&LOOP_TAG).unwrap().tracks {
        track.segments[Segment::OUT.0 as usize] = None;
    }
    let mut s = Sounds::new();
    let mut rng = Rng::new(5);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let members: Vec<Handle> = s.loops().get(h).unwrap().tracks.iter().flat_map(|t| t.members.clone()).collect();
    assert_eq!(members.len(), 4, "an in and a loop on each of two tracks");
    assert!(s.loop_stop(&mut rng, &t, &Flat(0.0), h, 1, &mut NullOwners));
    assert!(!s.loop_stop(&mut rng, &t, &Flat(0.0), h, 1, &mut NullOwners));
    for m in &members {
        assert_eq!(s.get(*m).unwrap().phase, Phase::Fading { since: 1, until: 4 });
    }
    // The ins play out on tick 3, before their fades end; the loops fade out.
    let ended: Vec<Reason> = (1..=4)
        .flat_map(|n| tick(&mut s, &mut rng, &t, n))
        .filter_map(|e| match e {
            TableEvent::Ended { reason, .. } => Some(reason),
            _ => None,
        })
        .collect();
    assert_eq!(ended, [Reason::PlayedOut, Reason::PlayedOut, Reason::Faded, Reason::Faded]);
    tick(&mut s, &mut rng, &t, 5);
    assert!(s.loops().is_empty());
}

#[test]
fn loops_step_in_slot_order() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(6);
    let a = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 1, SourceParams::default(), false, 0).unwrap();
    let b = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 2, SourceParams::default(), false, 0).unwrap();
    assert_eq!([a.index(), b.index()], [0, 1]);
    s.step(0, &mut NullOwners);
    // Both ins end on tick 3: loop 0's loop is admitted before loop 1's.
    let events = tick(&mut s, &mut rng, &t, 3);
    let starts: Vec<Handle> = events
        .iter()
        .filter_map(|e| match e {
            TableEvent::Started { handle, .. } => Some(*handle),
            _ => None,
        })
        .collect();
    assert_eq!(starts, [s.loops().get(a).unwrap().tracks[0].primary.unwrap(), s.loops().get(b).unwrap().tracks[0].primary.unwrap()]);
    // A freed row is taken first by the next loop, and steps first.
    s.loop_stop(&mut rng, &t, &Flat(0.0), a, 4, &mut NullOwners);
    for n in 4..12 {
        tick(&mut s, &mut rng, &t, n);
    }
    assert!(s.loops().get(a).is_none());
    let c = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 3, SourceParams::default(), false, 12).unwrap();
    assert_eq!(c.index(), 0);
    assert_eq!(s.loops().handles(), [c, b]);
}

#[test]
fn a_track_drops_an_instance_when_it_ends() {
    let t = tags(1, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(7);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let intro = s.loops().get(h).unwrap().tracks[0].members[0];
    assert_eq!(s.get(intro).unwrap().tag, IN);
    assert_eq!(s.get(intro).unwrap().owner, Owner::Loop { looping: h, track: 0 });
    tick(&mut s, &mut rng, &t, 3);
    assert!(!s.live(intro));
    assert_eq!(tags_of(&s, h), [LOOP]);
}

#[test]
fn the_tables_are_retails() {
    // In moves to the loop, which repeats; the alternate goes through its
    // transitions and back.
    assert_eq!(Segment::IN.next(false), Segment::LOOP);
    assert_eq!(Segment::LOOP.next(false), Segment::LOOP);
    assert_eq!(Segment::LOOP.next(true), Segment::ALT_TRANS_IN);
    assert_eq!(Segment::ALT_TRANS_IN.next(true), Segment::ALT_LOOP);
    assert_eq!(Segment::ALT_LOOP.next(false), Segment::ALT_TRANS_OUT);
    assert_eq!(Segment::ALT_TRANS_OUT.next(false), Segment::LOOP);
    assert!(Segment::ALT_LOOP.in_alternate() && !Segment::ALT_TRANS_OUT.in_alternate());
    assert_eq!([seconds_to_ticks(0.1), seconds_to_ticks(1.0), seconds_to_ticks(-1.0)], [3, 30, 0]);
}

#[test]
fn save_round_trips_loops() {
    let t = tags(1, 2, vec![DetailTag { tag: DETAIL, interval: [0.5, 3.0], flags: 0 }]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(8);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams([3; 17]), true, 0).unwrap();
    s.loop_stop(&mut rng, &t, &Flat(0.0), h, 1, &mut NullOwners);
    let bytes = s.encode();
    let back = Sounds::decode(Sounds::VERSION, &bytes).unwrap();
    assert_eq!(back.encode(), bytes);
    assert_eq!(back.loops().get(h), s.loops().get(h));
    // A table using only the original fields also reads as a v1 snapshot.
    let legacy = Sounds::decode(1, &bytes).unwrap();
    assert_eq!(legacy.encode(), bytes);
    assert_eq!(s.start_unknown(&mut rng, &t), Err(LoopError::UnknownTag(TagIndex(9))));
}

impl Sounds {
    fn start_unknown(&mut self, rng: &mut Rng, t: &TagTable) -> Result<Handle, LoopError> {
        self.loop_start(rng, t, &Flat(0.0), TagIndex(9), 0, SourceParams::default(), false, 0)
    }
}

#[test]
fn a_loop_is_found_by_tag_and_owner_a_playing_one_first() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(5);
    let a = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    assert_eq!(s.loop_find(LOOP_TAG, 7), Some(a));
    assert_eq!(s.loop_find(LOOP_TAG, 8), None);
    assert_eq!(s.loop_find(IN, 7), None);
    assert!(s.loop_stop(&mut rng, &t, &Flat(0.0), a, 1, &mut NullOwners));
    assert_eq!(s.loop_find(LOOP_TAG, 7), Some(a), "a stopped loop is still found");
    let b = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 1).unwrap();
    assert_eq!(s.loop_find(LOOP_TAG, 7), Some(b), "the playing one before the stopped one");
}

#[test]
fn a_new_source_is_where_the_next_segment_plays() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(6);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let mut moved = SourceParams::default();
    moved.0[5] = 0x4120_0000;
    assert!(s.loop_set_source(h, moved));
    tick(&mut s, &mut rng, &t, 3);
    let p = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.get(p).unwrap().source, moved);
}

#[test]
fn a_faded_loop_plays_no_out_and_is_freed_once_empty() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(7);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    assert!(!s.loop_free_silent(h), "the in plays");
    let intro = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert!(s.loop_fade_out(h, 1, 3, &mut NullOwners));
    assert!(!s.loop_fade_out(h, 1, 3, &mut NullOwners), "once");
    assert_eq!(tags_of(&s, h), [IN], "no out");
    assert_eq!(s.get(intro).unwrap().phase, Phase::Fading { since: 1, until: 4 });
    for n in 1..=5 {
        tick(&mut s, &mut rng, &t, n);
    }
    assert!(s.loops().get(h).is_none());
    assert!(s.instances().is_empty());
}

#[test]
fn a_loop_with_no_sound_is_freed_at_once() {
    let mut t = tags(0, 1, vec![]);
    t.loops.get_mut(&LOOP_TAG).unwrap().tracks[0].segments = [None; Segment::COUNT];
    let mut s = Sounds::new();
    let h = s.loop_start(&mut Rng::new(8), &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    assert!(s.loop_free_silent(h));
    assert!(s.loops().get(h).is_none());
}

/// What one event did to which sound: the order the host hears.
fn order(events: &[TableEvent]) -> Vec<(&'static str, Handle)> {
    events
        .iter()
        .map(|e| match e {
            TableEvent::Started { handle, .. } => ("start", *handle),
            TableEvent::Stopped { handle, .. } => ("stop", *handle),
            TableEvent::Ended { handle, .. } => ("end", *handle),
        })
        .collect()
}

#[test]
fn a_tick_runs_its_calls_then_the_loops_update_then_the_ends_as_the_guest_frame_does() {
    // The guest's order: the tick's calls (starts, stops) before the frame,
    // then in the frame `0x21b0e0` (a loop's next segment) before
    // `0x1290d0` (the instances' ends, in slot order).
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let intro = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    let early = s.admit(&mut rng, &t, Request::new(OUT), 0).unwrap();
    let long = s.admit(&mut rng, &t, Request::new(LOOP), 0).unwrap();
    let first = tick(&mut s, &mut rng, &t, 0);
    assert_eq!(order(&first), [("start", intro), ("start", early), ("start", long)]);
    match first[0] {
        TableEvent::Started { track, follows, .. } => assert_eq!((track, follows), (Some((h, 0)), None)),
        _ => unreachable!(),
    }
    let shot = s.admit(&mut rng, &t, Request::new(DETAIL), 3).unwrap();
    assert!(s.stop(long, 3, 3, &mut NullOwners));
    let events = tick(&mut s, &mut rng, &t, 3);
    let next = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(
        order(&events),
        [("start", shot), ("stop", long), ("start", next), ("end", intro), ("end", early)],
    );
    match events[2] {
        TableEvent::Started { track, follows, .. } => assert_eq!((track, follows), (Some((h, 0)), Some(intro)), "the loop continues the in"),
        _ => unreachable!(),
    }
    match events[0] {
        TableEvent::Started { track, follows, .. } => assert_eq!((track, follows), (None, None)),
        _ => unreachable!(),
    }
}

#[test]
fn a_track_sound_plays_at_its_loops_source_as_the_owner_moves_it() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let shot = s.admit(&mut rng, &t, Request::new(OUT), 0).unwrap();
    let mut moved = SourceParams::default();
    moved.0[3] = 5.0f32.to_bits();
    assert!(s.loop_set_source(h, moved));
    let intro = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    assert_eq!(s.sources(), [(intro, moved), (shot, SourceParams::default())]);
}

#[test]
fn a_loop_its_owner_left_is_freed_and_its_sounds_end_with_it() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    let intro = s.loops().get(h).unwrap().tracks[0].primary.unwrap();
    // Started this tick: reached.
    assert!(s.free_unrefreshed_loops().is_empty());
    tick(&mut s, &mut rng, &t, 1);
    s.loop_touch(h, false);
    assert!(s.free_unrefreshed_loops().is_empty(), "reached again");
    // The next tick nothing reaches it: freed, and the in is its sound no
    // more (`0x21bf00`): it ends on the next step, not on its end tick.
    assert_eq!(s.free_unrefreshed_loops(), [h]);
    assert!(s.loops().get(h).is_none());
    assert!(s.live(intro));
    let events = tick(&mut s, &mut rng, &t, 2);
    assert_eq!(order(&events), [("end", intro)], "owner gone, a tick before its end, and no next segment");
    assert!(matches!(events[0], TableEvent::Ended { reason: Reason::OwnerGone, .. }));
    assert!(s.instances().is_empty());
}

/// A music loop's one long segment would play on for minutes after the
/// loop is gone; and a loop started again over it would sound twice.
#[test]
fn a_loop_deleted_with_its_map_takes_its_music_with_it_and_a_new_one_sounds_once() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let a = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    tick(&mut s, &mut rng, &t, 3);
    let playing: Vec<Handle> = s.loops().get(a).unwrap().tracks[0].members.clone();
    assert_eq!(playing.len(), 1);
    // Map B starts: the loops go, with no one finishing their sounds first.
    s.loops_delete_all();
    let b = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 4).unwrap();
    let events = tick(&mut s, &mut rng, &t, 4);
    assert!(events.iter().any(|e| matches!(e, TableEvent::Ended { handle, reason: Reason::OwnerGone, .. } if *handle == playing[0])));
    assert!(!s.live(playing[0]), "map A's sound is gone");
    let sounding: Vec<Handle> = s.instances().iter().map(|(h, _)| h).collect();
    assert_eq!(sounding, s.loops().get(b).unwrap().tracks[0].members, "one sound, the new loop's");
}

#[test]
fn a_kept_loop_lives_while_a_sound_of_it_plays() {
    let t = tags(0, 1, vec![]);
    let mut s = Sounds::new();
    let mut rng = Rng::new(1);
    let h = s.loop_start(&mut rng, &t, &Flat(0.0), LOOP_TAG, 7, SourceParams::default(), false, 0).unwrap();
    s.loop_touch(h, true);
    assert!(s.free_unrefreshed_loops().is_empty());
    assert!(s.free_unrefreshed_loops().is_empty(), "flag bit 1 and the in plays");
    assert!(s.loops().get(h).is_some());
    // A stopping loop is left to its outs and its own free.
    assert!(s.loop_stop(&mut rng, &t, &Flat(0.0), h, 1, &mut NullOwners));
    s.loops.get_mut(h).unwrap().keep = false;
    assert!(s.free_unrefreshed_loops().is_empty());
}
