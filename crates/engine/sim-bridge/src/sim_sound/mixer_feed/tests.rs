use std::collections::HashMap;

use sim_sound::feed::{Ear, FeedKind};
use sim_sound::impulse::Selection;
use sound_clips::Clip;

use super::*;

const TAG: TagIndex = TagIndex(0xe100_0001);
const RATE: u32 = 48_000;

#[derive(Clone)]
enum Answer {
    Ready(Arc<Clip>),
    Pending,
    Refused,
    /// A stream of these runs.
    Chunks(Vec<Vec<i16>>),
    StereoChunks(Vec<Vec<i16>>),
}

/// Clips by key, which a test can change after the host holds them.
#[derive(Clone, Default)]
struct Fake {
    answers: Arc<Mutex<HashMap<ClipKey, Answer>>>,
    asked: Arc<Mutex<Vec<ClipKey>>>,
    /// Keys whose whole clip is still decoding, though a stream serves them.
    decoding: Arc<Mutex<Vec<ClipKey>>>,
    /// Keys that are codec (WMA) sounds.
    codec: Arc<Mutex<Vec<ClipKey>>>,
    /// Keys read ahead.
    prefetched: Arc<Mutex<Vec<ClipKey>>>,
}

impl Fake {
    fn pending_get(&self, key: ClipKey) {
        self.decoding.lock().unwrap().push(key);
    }
    fn codec(&self, key: ClipKey) {
        self.codec.lock().unwrap().push(key);
    }
    fn set(&self, key: ClipKey, a: Answer) {
        self.answers.lock().unwrap().insert(key, a);
    }
}

struct Runs {
    channels: u16,
    pcm: VecDeque<Vec<i16>>,
}

impl Chunks for Runs {
    fn channels(&self) -> u16 {
        self.channels
    }
    fn rate(&self) -> u32 {
        RATE
    }
    fn next_chunk(&mut self) -> Result<Option<Vec<i16>>, ClipError> {
        Ok(self.pcm.pop_front())
    }
}

impl Clips for Fake {
    fn get(&mut self, key: ClipKey) -> Result<Got, ClipError> {
        self.asked.lock().unwrap().push(key);
        if self.decoding.lock().unwrap().contains(&key) {
            return Ok(Got::Pending);
        }
        match self.answers.lock().unwrap().get(&key).cloned() {
            Some(Answer::Ready(c)) => Ok(Got::Ready(c)),
            Some(Answer::Pending) => Ok(Got::Pending),
            Some(Answer::Refused) | None => Err(ClipError::Refused("refused".into())),
            Some(Answer::Chunks(_) | Answer::StereoChunks(_)) => Err(ClipError::Failed("a stream".into())),
        }
    }
    fn stream(&mut self, key: ClipKey) -> Result<Box<dyn Chunks>, ClipError> {
        self.asked.lock().unwrap().push(key);
        match self.answers.lock().unwrap().get(&key).cloned() {
            Some(Answer::Chunks(runs)) => Ok(Box::new(Runs { channels: 1, pcm: runs.into() })),
            Some(Answer::StereoChunks(runs)) => Ok(Box::new(Runs { channels: 2, pcm: runs.into() })),
            _ => Err(ClipError::Refused("no stream".into())),
        }
    }
    fn is_codec(&mut self, key: ClipKey) -> bool {
        self.codec.lock().unwrap().contains(&key)
    }
    fn prefetch(&mut self, key: ClipKey) {
        self.prefetched.lock().unwrap().push(key);
    }
}

/// `ms` of mono at [`RATE`].
fn clip(ms: u32) -> Arc<Clip> {
    let frames = (RATE * ms / 1000) as usize;
    Arc::new(Clip { rate: RATE, channels: 1, pcm: vec![1000i16; frames].into() })
}

fn host() -> (MixerHost<Fake>, Fake, Arc<Mutex<audio::Mixer>>) {
    let mixer = Arc::new(Mutex::new(audio::Mixer::new(RATE)));
    let fake = Fake::default();
    (MixerHost::new(Arc::clone(&mixer), fake.clone()), fake, mixer)
}

fn handle(n: u32) -> Handle {
    Handle::from_raw(0xef73_0000 | n)
}

fn started(h: Handle, selection: (i8, i8), tick: u32) -> TableEvent {
    TableEvent::Started {
        handle: h,
        tag: TAG,
        object: None,
        class: 33,
        announcer: false,
        selection: Selection { range: selection.0, permutation: selection.1, chunk: 0 },
        gain: 0.0,
        pitch: 0.0,
        source: SourceParams::default(),
        looping: false,
        detail: false,
        level: 0.0,
        distance: [1.0, 100.0],
        submix_distance: false,
        track: None,
        follows: None,
        custom: u32::MAX,
        seed: 0,
        tick,
    }
}

/// Synthetic clips have no guest sound class or panner. Publish their
/// fixture level directly so tests can exercise the rest of the feed.
fn fixture_event(h: &mut MixerHost<Fake>, event: &TableEvent) {
    h.event(event);
    if let TableEvent::Started { handle, level, gain, .. } = *event {
        if let Some(voice) = h.voices.get_mut(&handle.raw()) {
            voice.base_db = Some(level + gain);
        }
    }
}

fn on_track(e: TableEvent, follows: Option<Handle>) -> TableEvent {
    match e {
        TableEvent::Started { handle: h, tag, selection, gain, pitch, source, detail, level, distance, submix_distance, tick, .. } => TableEvent::Started {
            handle: h,
            tag,
            object: None,
            class: 33,
            announcer: false,
            selection,
            gain,
            pitch,
            source,
            looping: true,
            detail,
            level,
            distance,
            submix_distance,
            track: Some((handle(90), 0)),
            follows,
            custom: u32::MAX,
            seed: 0,
            tick,
        },
        other => other,
    }
}

fn scene(tick: u32) -> Scene {
    Scene { gains: Vec::new(), tick, ears: [None; 4], sources: Vec::new(), local_objects: Vec::new(), local_players: 1 }
}

fn render(mixer: &Mutex<audio::Mixer>, ms: u32) {
    let mut out = vec![0.0f32; (RATE * ms / 1000) as usize * 2];
    lock(mixer).render(&mut out);
}

#[test]
fn a_start_plays_the_drawn_permutation() {
    let (mut h, fake, mixer) = host();
    let key = clip_key(TAG, 1, 2);
    fake.set(key, Answer::Ready(clip(100)));
    let mut e = started(handle(1), (1, 2), 0);
    if let TableEvent::Started { gain, level, pitch, .. } = &mut e {
        (*gain, *level, *pitch) = (-4.0, -2.0, 1200.0);
    }
    fixture_event(&mut h, &e);
    h.frame(&scene(0));
    assert_eq!(*fake.asked.lock().unwrap(), [key], "the selection the table drew, nothing else");
    let v = h.voice(handle(1)).unwrap();
    assert_eq!((v.frequency, v.volume_mb, v.streamed, v.position), (2 * RATE, -600, false, None));
    assert_eq!(lock(&mixer).buffer_count(), 1);
    assert_eq!(h.feed_counters().started, 1);
}

#[test]
fn live_channel_pitch_retunes_a_buffer_and_a_track_without_restarting_them() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    fake.set(clip_key(TAG, 0, 1), Answer::Chunks(vec![vec![1000; RATE as usize]]));
    let buffer = handle(1);
    let stream = handle(2);
    h.event(&started(buffer, (0, 0), 0));
    h.event(&on_track(started(stream, (0, 1), 0), None));
    for (tick, pitch) in [0.0, 1200.0, -1200.0, 0.0].into_iter().enumerate() {
        let mut frame = scene(tick as u32);
        let mix = sim_sound::feed::ChannelMix { db: 0.0, pitch, flat: None, distance: [1.0, 100.0], stereo_send_db: None };
        frame.gains.extend([(buffer, Some(mix)), (stream, Some(mix))]);
        h.frame(&frame);
        for voice in [buffer, stream] {
            assert_eq!(h.voice(voice).unwrap().frequency, [RATE, 2 * RATE, RATE / 2, RATE][tick]);
        }
    }
    assert_eq!(h.feed_counters().started, 2);
}

#[test]
fn current_channel_gain_replaces_the_admission_level() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    let handle = handle(1);
    h.event(&started(handle, (0, 0), 0));
    h.frame(&scene(0));
    assert_eq!(h.voice(handle).unwrap().volume_mb, audio::dsound::VOLUME_MIN_MB);
    let mut frame = scene(0);
    let mut panner_gains = [0.0; 12];
    panner_gains[4] = -6.0206; // Mono dry trim, panner +0x14.
    panner_gains[5] = -3.0; // Stereo send trim, panner +0x18.
    panner_gains[11] = -6.0206; // Stereo dry trim, panner +0x30.
    let flat = FlatMix {
        speakers: false,
        front_pair: false,
        ambient: false,
        surround: false,
        untrimmed_stereo: false,
        common_db: -2.0,
        room_db: -4.0,
        panner_gains,
        side_bins: [23, 24, 25],
    };
    // -2 common plus -6.0206 dry, and -2 common plus -4 room minus 3 stereo.
    assert_eq!(flat_bins(flat, 2), [(23, -802), (24, -802), (25, -900), (25, -900)]);
    // In the speaker path the dry trim still applies, and the room pair is
    // just the channel's -2 common and -4 class room gain.
    assert_eq!(flat_bins(FlatMix { speakers: true, ..flat }, 2), [(0, -802), (1, -802), (10, -600), (10, -600)]);
    let mix = sim_sound::feed::ChannelMix { db: -7.125, pitch: 0.0, flat: Some(flat), distance: [1.0, 100.0], stereo_send_db: Some(flat.stereo_send_db()) };
    frame.gains.push((handle, Some(mix)));
    h.frame(&frame);
    assert_eq!(h.voice(handle).unwrap().volume_mb, -712);
    frame.gains[0].1 = Some(sim_sound::feed::ChannelMix { db: -80.0, ..mix });
    h.frame(&frame);
    assert_eq!(h.voice(handle).unwrap().volume_mb, -6400);
    frame.gains[0].1 = None;
    h.frame(&frame);
    assert_eq!(h.voice(handle).unwrap().volume_mb, audio::dsound::VOLUME_MIN_MB);
}

#[test]
fn a_flat_weapon_uses_its_class_panner_at_two_and_ten_world_units() {
    let (mut h, fake, mixer) = host();
    let weapon = handle(1);
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    h.event(&started(weapon, (0, 0), 0));
    let Plays::Buffer(id) = h.voices[&weapon.raw()].plays else { panic!("weapon buffer") };
    let mut gains = [0.0; 12];
    gains[0] = -64.0; // First-person speaker front.
    gains[2] = -3.0; // Ambient front.
    gains[3] = -6.0; // Ambient back.
    gains[4] = -6.0206; // Mono dry.
    gains[7] = -2.0; // Surround front pair.
    gains[8] = -4.0; // Surround centre.
    gains[9] = -1.0; // Stereo front pair.
    gains[10] = -8.0; // Stereo centre.
    let flat = FlatMix {
        speakers: true, front_pair: true, ambient: true, surround: false, untrimmed_stereo: false,
        common_db: -2.0, room_db: -4.0, panner_gains: gains, side_bins: [23, 24, 25],
    };
    // The ambient panner ignores the first-person centre flag. Stereo
    // output omits its rear pair, surround adds it. The first-person
    // centre and front trims each come from their own layout column.
    for (mix, pairs) in [
        // Lockout weapon_fire (class 4): first person, no speaker flags, -9 dB room.
        (FlatMix { speakers: false, front_pair: false, ambient: false, surround: true, common_db: 0.0, room_db: -9.0, ..flat },
            vec![(23, -602), (24, -602), (25, -900)]),
        (flat, vec![(0, -1102), (1, -1102), (10, -400)]),
        (FlatMix { surround: true, ..flat }, vec![(0, -1102), (1, -1102), (4, -1402), (5, -1402), (10, -400)]),
        (FlatMix { ambient: false, ..flat }, vec![(0, -300), (1, -300), (2, -1000), (10, -400)]),
        (FlatMix { ambient: false, surround: true, ..flat }, vec![(0, -400), (1, -400), (2, -600), (10, -400)]),
    ] {
        for distance in [2.0, 10.0] {
            let mut frame = scene(0);
            frame.ears[0] = Some(Ear { position: [distance, 0.0, 0.0], ..EAR });
            frame.gains.push((weapon, Some(sim_sound::feed::ChannelMix { db: -3.0, pitch: 0.0, flat: Some(mix), distance: [3.0, 45.0], stereo_send_db: Some(mix.stereo_send_db()) })));
            h.frame(&frame);
            let mixer = lock(&mixer);
            let voice = mixer.buffer(id).unwrap().params();
            assert_eq!(voice.volume_mb, -300);
            assert_eq!(voice.mix_bins.as_deref(), Some(pairs.as_slice()));
        }
    }
}

#[test]
fn a_stop_ramps_the_buffer_down_over_the_fade() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.event(&TableEvent::Stopped { handle: handle(1), fade_ticks: 6, tick: 0 });
    h.frame(&scene(0));
    assert_eq!(h.voice(handle(1)).unwrap().volume_mb, 0);
    h.frame(&scene(3));
    assert_eq!(h.voice(handle(1)).unwrap().volume_mb, -602, "half way: 20 log 0.5");
    h.frame(&scene(6));
    assert_eq!(h.voice(handle(1)).unwrap().volume_mb, audio::dsound::VOLUME_MIN_MB);
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::Faded, tick: 6 });
    assert_eq!((h.held(), lock(&mixer).buffer_count()), (0, 0), "a faded sound goes at once");
}

#[test]
fn a_played_out_buffer_finishes_then_is_swept() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&scene(0));
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::PlayedOut, tick: 3 });
    h.frame(&scene(3));
    assert_eq!(lock(&mixer).buffer_count(), 1, "it plays to its own end");
    render(&mixer, 150);
    h.frame(&scene(4));
    assert_eq!((h.held(), lock(&mixer).buffer_count()), (0, 0));
}

#[test]
fn a_culled_voice_changes_no_sim_state() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
    for n in 0..=MAX_VOICES as u32 {
        fixture_event(&mut h, &started(handle(n), (0, 0), 0));
    }
    let culled = handle(MAX_VOICES as u32);
    // Its stop and end come all the same, and touch nothing.
    h.event(&TableEvent::Stopped { handle: culled, fade_ticks: 3, tick: 0 });
    h.event(&TableEvent::Ended { handle: culled, reason: Reason::Faded, tick: 3 });
    h.frame(&scene(0));
    assert_eq!((h.feed_counters().started, h.feed_counters().culled), (MAX_VOICES as u64, 1));
    assert!(h.voice(culled).is_none());
    assert_eq!(lock(&mixer).buffer_count(), MAX_VOICES);
}

#[test]
fn a_late_clip_starts_at_the_elapsed_offset() {
    let (mut h, fake, _) = host();
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::Pending);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&scene(0));
    assert!(h.voice(handle(1)).unwrap().waiting);
    fake.set(key, Answer::Ready(clip(1000)));
    // Three ticks: 100 ms in.
    h.frame(&scene(3));
    let v = h.voice(handle(1)).unwrap();
    assert!(!v.waiting);
    assert_eq!(v.cursor, f64::from(RATE / 10));
}

#[test]
fn a_clip_that_ended_while_decoding_is_dropped_and_counted() {
    let (mut h, fake, mixer) = host();
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::Pending);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&scene(7));
    assert!(h.voice(handle(1)).is_some(), "233 ms: still waiting");
    fake.set(key, Answer::Ready(clip(100)));
    h.frame(&scene(8));
    assert!(h.voice(handle(1)).is_none(), "267 ms: a 100 ms clip is over");
    assert_eq!(h.feed_counters().clip_pending_dropped, 1);
    assert_eq!(lock(&mixer).buffer_count(), 0);
}

#[test]
fn a_waiting_sound_that_plays_out_is_counted_as_dropped() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Pending);
    fake.set(clip_key(TAG, 0, 1), Answer::Pending);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    fixture_event(&mut h, &started(handle(2), (0, 1), 0));
    // The table's end comes before the clip is ready: never heard.
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::PlayedOut, tick: 1 });
    // A stop is no drop.
    h.event(&TableEvent::Ended { handle: handle(2), reason: Reason::Cleared, tick: 1 });
    assert!(h.voice(handle(1)).is_none() && h.voice(handle(2)).is_none());
    assert_eq!(h.feed_counters().clip_pending_dropped, 1);
}

#[test]
fn a_long_pending_clip_plays_from_its_stream_cut_to_the_offset() {
    let (mut h, fake, _) = host();
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::Pending);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&scene(7));
    assert!(h.voice(handle(1)).unwrap().waiting, "233 ms: still in time");
    // The decode is still going at 267 ms, and the stream can serve it.
    let runs = vec![vec![5i16; RATE as usize / 2]; 4];
    fake.set(key, Answer::Chunks(runs));
    // `get` answers a stream as a failure; a pending clip is asked first.
    fake.pending_get(key);
    h.frame(&scene(8));
    let v = h.voice(handle(1)).expect("not dropped");
    assert!(v.streamed && !v.waiting);
    assert_eq!(h.feed_counters().clip_pending_dropped, 0);
    assert!(h.feed_counters().streamed_chunks > 0);
}

#[test]
fn a_refused_clip_is_counted_and_nothing_else_plays() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Refused);
    fake.set(clip_key(TAG, 0, 1), Answer::Ready(clip(100)));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&scene(0));
    assert_eq!(h.feed_counters().clip_refused, 1);
    assert_eq!((h.held(), lock(&mixer).buffer_count()), (0, 0));
    assert_eq!(*fake.asked.lock().unwrap(), [clip_key(TAG, 0, 0)], "no other permutation is tried");
}

#[test]
fn retail_distance_ramp_uses_linear_gain_and_a_near_equal_bound_step() {
    let db = |distance, bounds| distance_db([0.0, 0.0, distance], bounds, false);
    assert_eq!(db(1.0, [2.0, 10.0]), 0.0);
    assert_eq!(millibels(db(6.0, [2.0, 10.0])), -1556); // 2/6 of the 0.5 ramp.
    assert_eq!(db(10.0, [2.0, 10.0]), -64.0);
    assert_eq!(db(12.0, [2.0, 10.0]), -64.0);
    assert_eq!(distance_db([0.0, 0.0, 12.0], [2.0, 10.0], true), 0.0);
    assert_eq!(distance_db([0.0, 0.0, 1.0], [2.0, 10.0], true), -64.0);
    assert_eq!(db(2.9999, [3.00005, 3.0]), 0.0);
    assert_eq!(db(3.0, [3.00005, 3.0]), -64.0);
    // The inverted ramp is full at the inner bound, then falls as inner/d.
    assert_eq!(millibels(db(10.0, [10.0, 5.0])), 0);
    assert_eq!(millibels(db(20.0, [10.0, 5.0])), -602);
}

#[test]
fn battle_rifle_fire_uses_world_units_and_attenuates_once() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    // Lockout BR fire_burst, ugh! playback row 66: 2 to 35 world units.
    // Start the channel at -4 dB so the voice and send gains are distinguishable.
    for separate in [false, true] {
        let handle = handle(1 + u32::from(separate));
        let mut event = started(handle, (0, 0), 0);
        if let TableEvent::Started { distance, submix_distance, level, .. } = &mut event {
            *distance = [2.0, 35.0];
            *submix_distance = separate;
            *level = -4.0;
        }
        fixture_event(&mut h, &event);
        // At 2 WU both factors are one. At 10 WU the linear gain is (2/10) * (25/33).
        for (front, distance_mb) in [(2.0, 0), (10.0, -1639)] {
            let mut frame = scene(0);
            frame.ears[0] = Some(EAR);
            frame.sources.push((handle, world_at(0.0, 0.0, front)));
            h.frame(&frame);
            let bus = h.voices[&handle.raw()].bus.unwrap();
            let voice_mb = h.voice(handle).unwrap().volume_mb;
            let mixer = lock(&mixer);
            let params = mixer.mix_in(bus).unwrap().params();
            assert_eq!(params.spatial.as_ref().unwrap().rolloff_factor, 0.0);
            assert_eq!(params.volume_mb, if separate { distance_mb } else { 0 });
            assert_eq!(voice_mb + params.volume_mb, -400 + distance_mb);
        }
    }
}

#[test]
fn a_moving_source_follows_its_marker() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    let at = |x: f32| {
        let mut s = SourceParams::default();
        s.0[0] = 1 << 24;
        s.0[3] = x.to_bits();
        s
    };
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    let ear = Ear { position: [0.0; 3], forward: [1.0, 0.0, 0.0], left: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] };
    let mut s = Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(ear), None, None, None], sources: vec![(handle(1), at(5.0))] };
    h.frame(&s);
    assert_eq!(h.voice(handle(1)).unwrap().position, Some([0.0, 0.0, 5.0]), "5 ahead");
    s.sources = vec![(handle(1), at(-8.0))];
    h.frame(&s);
    assert_eq!(h.voice(handle(1)).unwrap().position, Some([0.0, 0.0, -8.0]), "behind now");
    // The curve reaches retail's -64 dB floor by the maximum.
    s.sources = vec![(handle(1), at(150.0))];
    h.frame(&s);
    assert_eq!(h.voice(handle(1)).unwrap().volume_mb, -6400);
}

#[test]
fn a_world_sound_with_no_listener_is_silent_and_a_flat_one_is_not() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    let space = |space: u32| {
        let mut s = SourceParams::default();
        s.0[0] = space << 24;
        s
    };
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    fixture_event(&mut h, &started(handle(2), (0, 0), 0));
    let s = Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [None; 4], sources: vec![(handle(1), space(1)), (handle(2), space(0))] };
    h.frame(&s);
    let (world, flat) = (h.voice(handle(1)).unwrap(), h.voice(handle(2)).unwrap());
    assert_eq!((world.volume_mb, world.position), (audio::dsound::VOLUME_MIN_MB, None), "not heard at the head");
    assert_eq!((flat.volume_mb, flat.position), (0, None), "a 2D sound plays flat");
}

#[test]
fn split_screen_weapon_gain_follows_the_nearest_listener_each_frame() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    let weapon = handle(1);
    let mut shot = started(weapon, (0, 0), 0);
    if let TableEvent::Started { distance, .. } = &mut shot {
        *distance = [2.0, 35.0]; // Battle rifle fire burst, Lockout.
    }
    fixture_event(&mut h, &shot);
    let far = Ear { position: [100.0, 0.0, 0.0], ..EAR };
    let mut frame = scene(0);
    // Either user can be nearest as the cameras move; a hole separates them.
    for (distance, ears, expected_mb) in [
        (2.0, [Some(far), None, Some(EAR), None], 0),
        (10.0, [Some(EAR), None, Some(far), None], -1639),
    ] {
        frame.ears = ears;
        frame.sources = vec![(weapon, world_at(0.0, 0.0, distance))];
        h.frame(&frame);
        let voice = h.voice(weapon).unwrap();
        assert_eq!(voice.position, Some([0.0, 0.0, distance]));
        assert_eq!(voice.volume_mb, expected_mb);
    }
}

/// Exercise the frame entry without a preceding effect tick. The first
/// camera pose has never reached a listener row, and the second moves it.
#[test]
fn the_sound_frame_refreshes_the_gameplay_listener_before_mixing() {
    use crate::sim_sound::entries::{self, Body, Table};
    use guest_layout::entry::{self, Cx, EntryFuture, Regs};
    use guest_layout::testing::FakeGuest;
    use sim_sound::instances::{Flat, TagTable};

    let (mut host, clips, mixer) = host();
    clips.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    let mut weapon = started(handle(1), (0, 0), 0);
    if let TableEvent::Started { source, distance, gain, .. } = &mut weapon {
        *source = world_at(0.0, 0.0, 102.0);
        *distance = [2.0, 35.0];
        *gain = -4.0;
    }
    fixture_event(&mut host, &weapon);
    let mut table = Table::new(Arc::new(TagTable::default()), Arc::new(Flat(0.0)));
    table.set_host(Box::new(host));
    let table = Arc::new(Mutex::new(table));
    let service = entries::ENTRIES.iter().find(|e| e.body == Body::Service).unwrap();
    let frame = move |cx: Cx| -> EntryFuture { Box::pin(entries::run(cx, Arc::clone(&table), service)) };

    const GLOBALS: u32 = 0x600000;
    const USERS: u32 = 0x601000;
    const PLAYERS: u32 = 0x602000;
    const OBJECTS: u32 = 0x603000;
    const UNIT: u32 = 0x604000;
    const CAMERA: u32 = 0x4e9c8c;
    const STACK: u32 = 0x700000;
    let mut g = FakeGuest::new();
    g.map(STACK - 0x1000, 0x2000)
        .put_u32(guest_layout::points::GAME_TIME.base, 0x612000).put_u32(0x612008, 0)
        .put_u32(guest_layout::points::SOUND_GLOBALS.base, GLOBALS).put(GLOBALS + 0x78, &[1, 1, 1])
        .put_u32(0x4e6948, 0x610000).put_u8(0x611120, 1)
        .put_u32(0x4e8c20, USERS).put_u32(USERS + 0xc, 0xe1000000)
        .put(USERS + 0x10, &[0xff; 12])
        .put_u32(0x4e8c24, PLAYERS).put_u32(PLAYERS + 0x44, PLAYERS + 0x100)
        .put_u32(PLAYERS + 0x12c, 0xe2000000)
        .put_u32(0x4e0300, OBJECTS).put_u32(OBJECTS + 0x44, OBJECTS + 0x100)
        .put_u32(OBJECTS + 0x108, UNIT).put_u32(UNIT + 0x14, u32::MAX)
        .put_f32(0x45dbc0, 1.0).put_u32(0x4e8c44 + 0xc, 0x23c110)
        .put_u16(0x4686c4, 0).put_u16(CAMERA + 0x10, u16::MAX)
        .put_f32(CAMERA + 0x20, 1.0).put_f32(CAMERA + 0x34, 1.0);
    // No map environment; its four default vectors point to mapped data.
    g.put_u32(GLOBALS + 0x1b0, u32::MAX).put_u32(GLOBALS + 0x1cc, u32::MAX);
    for ptr in [0x4687a8, 0x4687b0, 0x468788, 0x4687a4] {
        g.put_u32(ptr, CAMERA + 0x14);
    }
    for (camera_x, expected_mb) in [(100.0, -400), (92.0, -2039)] {
        g.put_f32(CAMERA, camera_x);
        let run = entry::testing::run(&frame, g, Regs { esp: STACK, ..Regs::default() }, |c, _| {
            assert_eq!(c.target, 0x220790, "listener environment");
            Regs::default()
        });
        assert!(run.result.is_ok(), "{:?}", run.result);
        let levels = lock(&mixer).voice_levels();
        assert_eq!(levels.iter().find(|v| v.kind == "buffer").unwrap().volume_mb, expected_mb);
        g = run.guest;
    }
}

/// The guest's listener, which faces +x (Halo's own forward), not +z.
fn face_x(mixer: &Mutex<audio::Mixer>) {
    let mut m = lock(mixer);
    let l = m.listener_mut();
    l.front = audio::dsound::Vec3::new(1.0, 0.0, 0.0);
    l.top = audio::dsound::Vec3::new(0.0, 1.0, 0.0);
}

fn world_at(right: f32, up: f32, front: f32) -> SourceParams {
    let mut s = SourceParams::default();
    s.0[0] = 1 << 24;
    // The test's `Ear` has right as its -y and front as its x.
    (s.0[3], s.0[4], s.0[5]) = (front.to_bits(), (-right).to_bits(), up.to_bits());
    s
}

const EAR: Ear = Ear { position: [0.0; 3], forward: [1.0, 0.0, 0.0], left: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] };

/// The mixer's listener is not the default: the guest sets it facing +x. A
/// position in the game's right, up and front must reach the mixer in that
/// listener's axes, or ahead is heard to the side.
#[test]
fn a_position_is_given_in_the_mixers_listener_axes() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    face_x(&mixer);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    // 5 ahead and 2 to the right.
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(EAR), None, None, None], sources: vec![(handle(1), world_at(2.0, 0.0, 5.0))] });
    let p = h.voice(handle(1)).unwrap().position.unwrap();
    // The listener's front is +x and its right is top x front = -z.
    assert!((p[0] - 5.0).abs() < 1e-5 && p[1].abs() < 1e-5 && (p[2] + 2.0).abs() < 1e-5, "{p:?}");
    let direction = lock(&mixer).voice_levels().into_iter().find_map(|v| v.spatial).unwrap();
    assert!(direction.front > 0.8, "ahead is mostly front, not side: {}", direction.front);
    assert!(direction.pan[1] > direction.pan[0], "to the right: {:?}", direction.pan);
}

#[test]
fn a_positioned_sound_plays_through_its_own_3d_submix_and_a_flat_one_does_not() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    fixture_event(&mut h, &started(handle(2), (0, 0), 0));
    let s = Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(EAR), None, None, None], sources: vec![(handle(1), world_at(0.0, 0.0, 5.0)), (handle(2), SourceParams::default())] };
    h.frame(&s);
    let voices = h.voices();
    let of = |n: u32| *voices.iter().find(|v| v.handle == handle(n).raw()).unwrap();
    let (placed, plain) = (of(1), of(2));
    assert!(placed.bus.is_some(), "a positioned sound has a submix");
    assert_eq!(plain.bus, None, "a 2D sound has none");
    let m = lock(&mixer);
    assert_eq!(m.mix_in_count(), 1);
    let rows = m.voice_levels();
    let buffer = rows.iter().find(|r| Some(r.id) == placed.voice).unwrap();
    assert!(buffer.spatial.is_none(), "the position is the submix's");
    let bins = buffer.bins.as_ref().expect("sent to the submix");
    assert_eq!(bins.len(), 1);
    assert_eq!(buffer.sends_to, [placed.bus.unwrap()]);
    let flat = rows.iter().find(|r| Some(r.id) == plain.voice).unwrap();
    assert_eq!(flat.bins, None, "a 2D sound plays the plain path");
}

#[test]
fn a_positioned_sound_takes_an_object_slot_and_leaves_the_bed() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    lock(&mixer).set_object_slots(2);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(EAR), None, None, None], sources: vec![(handle(1), world_at(0.0, 0.0, 5.0))] });
    let width = lock(&mixer).frame_width();
    let mut out = vec![9.0f32; 480 * width];
    lock(&mixer).render_wide(&mut out, None);
    let slots = lock(&mixer).object_assignments();
    assert_eq!(slots.iter().flatten().count(), 1, "{slots:?}");
    for frame in out.chunks_exact(width) {
        assert_eq!(&frame[..2], &[0.0, 0.0], "nothing in the bed");
        assert!(frame[2] > 0.0, "the object carries the sound: {frame:?}");
        // Straight ahead in the listener's frame.
        assert!(frame[5] > 0.99, "{frame:?}");
    }
}

#[test]
fn a_stereo_clip_sends_both_channels_to_the_submix_at_half() {
    let (mut h, fake, mixer) = host();
    let stereo = Arc::new(Clip { rate: RATE, channels: 2, pcm: vec![1000i16; (RATE / 5) as usize].into() });
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(stereo));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(EAR), None, None, None], sources: vec![(handle(1), world_at(0.0, 0.0, 5.0))] });
    let id = h.voices()[0].voice.unwrap();
    let rows = lock(&mixer).voice_levels();
    let bins = rows.iter().find(|r| r.id == id).unwrap().bins.clone().unwrap();
    assert_eq!(bins.len(), 2);
    assert_eq!(bins[0], bins[1]);
    assert_eq!(bins[0].1, -602, "half each, so left plus right is unity");
}

#[test]
fn a_submix_goes_with_its_sound() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
    fake.set(clip_key(TAG, 0, 1), Answer::Ready(clip(1000)));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    fixture_event(&mut h, &started(handle(2), (0, 1), 0));
    let sources = vec![(handle(1), world_at(0.0, 0.0, 5.0)), (handle(2), world_at(1.0, 0.0, 5.0))];
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(EAR), None, None, None], sources: sources.clone() });
    assert_eq!(lock(&mixer).mix_in_count(), 2);
    // Stopped for good: voice and submix go at once.
    h.event(&TableEvent::Ended { handle: handle(2), reason: Reason::Faded, tick: 1 });
    let buffers = lock(&mixer).buffer_count();
    let submixes = lock(&mixer).mix_in_count();
    assert_eq!((buffers, submixes), (1, 1));
    // Played out: the buffer finishes, then both are swept.
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::PlayedOut, tick: 3 });
    render(&mixer, 300);
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 9, ears: [Some(EAR), None, None, None], sources });
    let buffers = lock(&mixer).buffer_count();
    let submixes = lock(&mixer).mix_in_count();
    assert_eq!((h.held(), buffers, submixes), (0, 0, 0));
    // A clear takes the submixes too.
    fixture_event(&mut h, &started(handle(3), (0, 1), 9));
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 9, ears: [Some(EAR), None, None, None], sources: vec![(handle(3), world_at(0.0, 0.0, 5.0))] });
    assert_eq!(lock(&mixer).mix_in_count(), 1);
    h.clear();
    assert_eq!(lock(&mixer).mix_in_count(), 0);
}

#[test]
fn a_track_streams_submix_lives_and_goes_with_the_stream() {
    let (mut h, fake, mixer) = host();
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run; 3]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&Scene { local_objects: Vec::new(), local_players: 0, gains: Vec::new(), tick: 0, ears: [Some(EAR), None, None, None], sources: vec![(handle(1), world_at(0.0, 0.0, 5.0))] });
    let streams = lock(&mixer).stream_count();
    let submixes = lock(&mixer).mix_in_count();
    assert_eq!((streams, submixes), (1, 1));
    assert!(h.voices()[0].bus.is_some());
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::Faded, tick: 3 });
    let streams = lock(&mixer).stream_count();
    let submixes = lock(&mixer).mix_in_count();
    assert_eq!((streams, submixes), (0, 0));
}

#[test]
fn a_music_track_streams_from_chunks() {
    let (mut h, fake, mixer) = host();
    // Twenty runs of 100 ms.
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run; 20]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&scene(0));
    assert!(h.voice(handle(1)).unwrap().streamed);
    assert_eq!(lock(&mixer).buffer_count(), 0);
    assert_eq!(lock(&mixer).stream_count(), 1);
    assert_eq!(h.feed_counters().streamed_chunks, 10, "1000 ms ahead");
    render(&mixer, 300);
    h.frame(&scene(9));
    assert_eq!(h.feed_counters().streamed_chunks, 13, "kept 1000 ms ahead of the cursor");
    render(&mixer, 1000);
    h.frame(&scene(40));
    assert_eq!(h.feed_counters().streamed_chunks, 20);
}

#[test]
fn a_following_segment_queues_on_its_predecessors_stream() {
    let (mut h, fake, mixer) = host();
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run.clone(); 2]));
    fake.set(clip_key(TAG, 0, 1), Answer::Chunks(vec![run.clone(); 2]));
    fake.set(clip_key(TAG, 0, 2), Answer::Chunks(vec![run; 2]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&scene(0));
    render(&mixer, 180);
    // The table's order on the seam tick: the next segment, then the end.
    fixture_event(&mut h, &on_track(started(handle(2), (0, 1), 6), Some(handle(1))));
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::PlayedOut, tick: 6 });
    h.frame(&scene(6));
    assert_eq!(lock(&mixer).stream_count(), 1, "one stream: no gap at the seam");
    assert!(h.voice(handle(2)).unwrap().streamed);
    assert_eq!(h.feed_counters().seam_cuts, 0);
    // An overlay on the same track follows nothing: a stream of its own.
    fixture_event(&mut h, &on_track(started(handle(3), (0, 2), 6), None));
    h.frame(&scene(6));
    assert_eq!(lock(&mixer).stream_count(), 2);
    // The last member's stop takes the stream with it.
    h.event(&TableEvent::Ended { handle: handle(2), reason: Reason::Faded, tick: 9 });
    h.event(&TableEvent::Ended { handle: handle(3), reason: Reason::Faded, tick: 9 });
    assert_eq!((h.held(), lock(&mixer).stream_count()), (0, 0));
}

#[test]
fn a_segment_the_sim_starts_early_is_cut_in_by_the_excess_lead() {
    let (mut h, fake, mixer) = host();
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run.clone(); 3]));
    fake.set(clip_key(TAG, 0, 1), Answer::Chunks(vec![run; 3]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&scene(0));
    // 300 ms queued, none played: the next segment comes 234 ms early.
    fixture_event(&mut h, &on_track(started(handle(2), (0, 1), 2), Some(handle(1))));
    h.frame(&scene(2));
    assert_eq!(h.feed_counters().seam_cuts, 1);
    assert_eq!(lock(&mixer).stream_count(), 1);
}

#[test]
fn clear_takes_every_voice_at_once() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
    fake.set(clip_key(TAG, 0, 1), Answer::Chunks(vec![vec![0; 100]]));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    fixture_event(&mut h, &on_track(started(handle(2), (0, 1), 0), None));
    h.frame(&scene(0));
    h.clear();
    // One guard at a time: two in a statement would deadlock on the mutex.
    let buffers = lock(&mixer).buffer_count();
    let streams = lock(&mixer).stream_count();
    assert_eq!((h.held(), buffers, streams), (0, 0, 0));
}

/// `radio_default`'s rows: the "both" filter scaled from 1200 Hz to
/// 2400 Hz over the sound's scale, and `sfx_mono_distortion`.
fn radio() -> PlaybackFx {
    use sim_sound::feed::{DspEffectParams, EffectSend, FilterRow, PlaybackParam};
    let p = |a: f32, b: f32| PlaybackParam { scale: [a, b], random: [0.0, 0.0] };
    PlaybackFx {
        seed: 3,
        filter: Some(FilterRow { kind: 2, width: 1, params: [p(1200.0, 2400.0), p(3.0, 3.0), p(150.0, 150.0), p(-64.0, -64.0)] }),
        effect: Some(EffectSend { bin: 0xd, effect: DspEffectParams::MonoDistortion([0.25, 120.0, -30.0, 0.5, 80.0, -30.0, 0.5]), radio_3d: false }),
        ..PlaybackFx::default()
    }
}

#[test]
fn a_playback_filters_its_voice_and_sends_it_to_its_effect() {
    let (mut h, fake, mixer) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    let fx = radio();
    h.playback(handle(1), &fx);
    h.frame(&scene(0));
    let Plays::Buffer(id) = h.voices[&handle(1).raw()].plays else { panic!("a buffer") };
    let bus = h.effects[&0xd];
    {
        let m = lock(&mixer);
        let p = m.buffer(id).unwrap().params();
        assert_eq!(p.fx.filter, crate::sim_sound::voice_fx::filter_at(&fx, 0.0, 1));
        assert!(!p.fx.filter.is_bypass());
        assert_eq!(p.mix_bins, Some(vec![(0xd, 0)]), "only the effect's input bin");
        let e = m.mix_in(bus).unwrap();
        assert_eq!(e.input_bin(), 0xd);
        assert_eq!(e.params().fx.dsp, Some(audio::dspfx::DspEffect::MonoDistortion { params: [0.25, 120.0, -30.0, 0.5, 80.0, -30.0, 0.5] }));
    }
    // The scale moves: the filter is drawn again at it.
    let mut source = SourceParams::default();
    source.0[1] = 1.0f32.to_bits();
    h.frame(&Scene { sources: vec![(handle(1), source)], ..scene(1) });
    let filter = lock(&mixer).buffer(id).unwrap().params().fx.filter;
    assert_eq!(filter, crate::sim_sound::voice_fx::filter_at(&fx, 1.0, 1));
    assert_ne!(filter, crate::sim_sound::voice_fx::filter_at(&fx, 0.0, 1));
    // A voice with no playback is untouched; the effect goes with a clear.
    fake.set(clip_key(TAG, 0, 1), Answer::Ready(clip(1000)));
    fixture_event(&mut h, &started(handle(2), (0, 1), 1));
    h.frame(&scene(1));
    let Plays::Buffer(plain) = h.voices[&handle(2).raw()].plays else { panic!("a buffer") };
    assert!(lock(&mixer).buffer(plain).unwrap().params().fx.filter.is_bypass());
    h.clear();
    assert!(lock(&mixer).mix_in(bus).is_none());
    assert!(h.effects.is_empty());
}

#[test]
fn positioned_radio_uses_authored_gain_at_any_camera_distance() {
    let (mut h, fake, mixer) = host();
    let radio_handle = handle(1);
    let world_handle = handle(2);
    let radio_key = clip_key(TAG, 0, 0);
    fake.set(radio_key, Answer::Chunks(vec![vec![1000; RATE as usize]]));
    fake.codec(radio_key);
    fake.set(clip_key(TAG, 0, 1), Answer::Ready(clip(1000)));
    for (hnd, perm) in [(radio_handle, 0), (world_handle, 1)] {
        let mut event = started(hnd, (0, perm), 0);
        if let TableEvent::Started { level, distance, .. } = &mut event {
            *level = -6.0;
            *distance = [2.0, 10.0];
        }
        fixture_event(&mut h, &event);
    }
    let mut playback = radio();
    playback.effect.as_mut().unwrap().radio_3d = true;
    h.playback(radio_handle, &playback);
    for (front, world_mb) in [(2.0, -600), (30.0, -6400)] {
        let mut frame = scene(0);
        frame.ears[0] = Some(EAR);
        frame.sources = [radio_handle, world_handle].map(|hnd| (hnd, world_at(0.0, 0.0, front))).to_vec();
        h.frame(&frame);
        assert_eq!(h.voice(radio_handle).unwrap().volume_mb, -600);
        assert_eq!(h.voice(world_handle).unwrap().volume_mb, world_mb);
        let Plays::Track(track) = h.voices[&radio_handle.raw()].plays else { panic!("a codec stream") };
        let id = lock_tracks(&h.tracks).map[&track].stream;
        assert_eq!(lock(&mixer).stream(id).unwrap().params().mix_bins, Some(vec![(0xd, 0)]));
    }
    h.event(&TableEvent::Stopped { handle: radio_handle, fade_ticks: 2, tick: 0 });
    h.frame(&Scene { ears: [Some(EAR), None, None, None], ..scene(1) });
    assert_eq!(h.voice(radio_handle).unwrap().volume_mb, -1202);
}

#[test]
fn positioned_stereo_radio_sends_both_channels_at_the_panner_trim() {
    let (mut h, fake, mixer) = host();
    let handle = handle(1);
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::StereoChunks(vec![[8192, 4096].repeat((RATE / 10) as usize)]));
    fake.codec(key);
    h.event(&started(handle, (0, 0), 0));
    let mut playback = radio();
    let send = playback.effect.as_mut().unwrap();
    send.radio_3d = true;
    let bin = send.bin;
    h.playback(handle, &playback);
    lock(&mixer).set_taps(&[bin]);
    let id = audio::StreamId::from_raw(h.voices()[0].voice.unwrap());
    for (right, front, trim, send_mb) in [(0.0, 2.0, -3.0, -300), (30.0, -10.0, -9.0, -900)] {
        let mut frame = scene(0);
        frame.ears[0] = Some(EAR);
        frame.sources = vec![(handle, world_at(right, 0.0, front))];
        frame.gains = vec![(handle, Some(sim_sound::feed::ChannelMix {
            db: -6.0,
            pitch: 0.0,
            distance: [2.0, 10.0],
            flat: None,
            stereo_send_db: Some(trim),
        }))];
        h.frame(&frame);
        let voice = h.voice(handle).unwrap();
        assert_eq!((voice.volume_mb, voice.position), (-600, None));
        let mut m = lock(&mixer);
        assert_eq!(m.stream(id).unwrap().params().mix_bins.as_deref(), Some(&[(bin, send_mb); 2][..]));
        let mut main = [0.0; 128];
        m.render(&mut main);
        let tap = m.take_tap(bin);
        let gain = audio::dsound::mb_to_gain(-600) * audio::dsound::mb_to_gain(send_mb);
        assert_eq!(tap.len(), main.len() / 2);
        assert!(tap.iter().all(|&sample| (sample - 0.375 * gain).abs() < 1e-6));
    }
}

#[test]
fn flat_stereo_radio_uses_the_panner_send_on_the_main_mix() {
    let (mut h, fake, mixer) = host();
    h.set_pad(Some(true));
    let handle = handle(1);
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::StereoChunks(vec![[8192, 4096].repeat((RATE / 10) as usize)]));
    fake.codec(key);
    let mut event = started(handle, (0, 0), 0);
    if let TableEvent::Started { class, .. } = &mut event {
        *class = sim_sound::class::GAME_EVENT;
    }
    h.event(&event);
    let playback = radio();
    let send = playback.effect.unwrap().bin;
    h.playback(handle, &playback);
    lock(&mixer).set_taps(&[send]);
    let mut frame = scene(0);
    for trim in [-3.0, -9.0] {
        let mut panner_gains = [0.0; 12];
        panner_gains[5] = trim;
        let flat = FlatMix {
            speakers: true,
            front_pair: false,
            ambient: false,
            surround: false,
            untrimmed_stereo: false,
            common_db: 0.0,
            room_db: 0.0,
            panner_gains,
            side_bins: [0; 3],
        };
        frame.gains = vec![(handle, Some(sim_sound::feed::ChannelMix {
            db: -6.0,
            pitch: 0.0,
            distance: [1.0, 100.0],
            flat: Some(flat),
            stereo_send_db: Some(flat.stereo_send_db()),
        }))];
        h.frame(&frame);
        let mut main = [0.0; 128];
        let mut side = [0.0; 128];
        let mut m = lock(&mixer);
        m.render_split(&mut main, Some(&mut side));
        let tap = m.take_tap(send);
        let gain = audio::dsound::mb_to_gain(-600) * audio::dsound::mb_to_gain((trim * 100.0) as i32);
        assert_eq!(tap.len(), main.len() / 2);
        assert!(tap.iter().all(|&sample| (sample - 0.375 * gain).abs() < 1e-6));
        assert!(main.iter().any(|&sample| sample != 0.0));
        assert!(side.iter().all(|&sample| sample == 0.0));
    }
}

#[test]
fn every_feed_voice_names_its_sound() {
    let (mut h, fake, mixer) = host();
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run.clone(); 2]));
    fake.set(clip_key(TAG, 0, 1), Answer::Chunks(vec![run; 2]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    // A one-shot buffer, and a one-shot whose clip is still decoding.
    fake.set(clip_key(TAG, 1, 2), Answer::Ready(clip(100)));
    fixture_event(&mut h, &started(handle(3), (1, 2), 0));
    fake.set(clip_key(TAG, 0, 3), Answer::Pending);
    fixture_event(&mut h, &started(handle(4), (0, 3), 0));
    fixture_event(&mut h, &on_track(started(handle(2), (0, 1), 0), None));
    h.frame(&scene(0));
    let voices = h.voices();
    assert_eq!(voices.len(), 4, "the buffer and the waiting sound are listed too");
    let of = |n: u32| *voices.iter().find(|v| v.handle == handle(n).raw()).unwrap();
    let (one, two, buffer, waiting) = (of(1), of(2), of(3), of(4));
    assert_ne!(one.voice, two.voice, "an unfollowed track has a stream of its own");
    for v in [one, two] {
        assert_eq!((v.kind, v.tag, v.looping), (FeedKind::Stream, TAG.0, Some((handle(90).raw(), 0))));
    }
    assert_eq!((one.range, one.permutation, two.permutation), (0, 0, 1));
    assert_eq!((buffer.kind, buffer.range, buffer.permutation, buffer.looping), (FeedKind::Buffer, 1, 2, None));
    assert!(buffer.voice.is_some());
    assert_eq!((waiting.kind, waiting.voice), (FeedKind::Waiting, None));
    assert_eq!(lock(&mixer).stream_count(), 2);
}

/// A clip still decoding past the late limit plays from its stream, a
/// one-shot with no loop: it is listed with its stream's id.
#[test]
fn a_late_one_shot_on_a_stream_is_listed_with_its_stream() {
    let (mut h, fake, mixer) = host();
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::Chunks(vec![vec![500i16; (RATE / 10) as usize]; 3]));
    fake.pending_get(key);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    h.frame(&scene(0));
    assert_eq!(h.voices()[0].kind, FeedKind::Waiting);
    h.frame(&scene(TICKS_PER_SECOND));
    let v = h.voices()[0];
    assert_eq!((v.kind, v.looping), (FeedKind::Stream, None));
    assert!(v.voice.is_some());
    assert_eq!(lock(&mixer).stream_count(), 1);
}

/// A loop whose owner is gone ends its track sound `OwnerGone` (not played
/// out): its stream goes with it, so the loop asked for again plays on one
/// stream, not beside the old one.
#[test]
fn a_loop_that_left_takes_its_stream_and_the_next_one_plays_on_one() {
    let (mut h, fake, mixer) = host();
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run.clone(); 2]));
    fake.set(clip_key(TAG, 0, 1), Answer::Chunks(vec![run; 2]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&scene(0));
    assert_eq!(lock(&mixer).stream_count(), 1);
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::OwnerGone, tick: 3 });
    fixture_event(&mut h, &on_track(started(handle(2), (0, 1), 3), None));
    h.frame(&scene(3));
    assert_eq!(h.voices().len(), 1);
    assert_eq!(lock(&mixer).stream_count(), 1, "one stream per looping sound");
}

/// A played-out track plays out only the packets queued when its sound
/// ended — retail's finish releases the channel (`0x127320`'s `0x12a5d0`)
/// — never the reader's tail, so a menu track orphaned over a map load
/// cannot play its file out beside the next map's sounds.
#[test]
fn a_played_out_track_drains_its_queue_not_its_reader() {
    let (mut h, fake, mixer) = host();
    // Six seconds of file, a chunk a tenth of a second.
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run; 60]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&scene(0));
    assert_eq!(lock(&mixer).stream_count(), 1);
    h.event(&TableEvent::Ended { handle: handle(1), reason: Reason::PlayedOut, tick: 3 });
    for t in 4..=15 {
        h.frame(&scene(t));
        render(&mixer, 100);
    }
    assert_eq!(h.feed_counters().streamed_chunks, 10, "only the 1000 ms the start queued");
    assert_eq!((h.held(), lock(&mixer).stream_count()), (0, 0), "the queue plays out and the stream goes");
}

/// The feeder thread keeps a track's stream fed with no guest frame at all:
/// a frame that takes seconds (a CPU-bound sim, a load) no longer starves
/// music or dialogue. One frame starts the track, then the output renders
/// 1.5 s, more than the 1 s the start queued, and the stream never runs dry.
#[test]
fn a_stream_keeps_its_playout_fed_with_no_guest_frames() {
    let (mut h, fake, mixer) = host();
    let run = vec![500i16; (RATE / 10) as usize];
    fake.set(clip_key(TAG, 0, 0), Answer::Chunks(vec![run; 50]));
    fixture_event(&mut h, &on_track(started(handle(1), (0, 0), 0), None));
    h.frame(&scene(0));
    assert_eq!(h.feed_counters().streamed_chunks, 10);
    h.spawn_feeder(Duration::from_millis(1)).unwrap();
    let id = h.voices()[0].voice.unwrap();
    let mut rendered = 0u64;
    for _ in 0..30 {
        // The feeder tops up to 1000 ms past the cursor, a 100 ms chunk at a time.
        let want = (rendered + 1000).div_ceil(100);
        let deadline = timeline::host_clock::Instant::now() + Duration::from_secs(10);
        while h.feed_counters().streamed_chunks < want {
            assert!(timeline::host_clock::Instant::now() < deadline, "no top-up past {rendered} ms");
            std::thread::sleep(Duration::from_millis(1));
        }
        let pending = lock(&mixer).stream(audio::StreamId::from_raw(id)).map(|s| s.pending());
        assert!(pending.is_some_and(|p| p > 0), "dry at {rendered} ms");
        render(&mixer, 50);
        rendered += 50;
    }
    assert_eq!(lock(&mixer).stream_health().starves, 0);
    drop(h);
}

/// A codec (WMA) one-shot, a line of dialogue, plays from a stream at its
/// start, as Halo plays it on a sound core stream: it never waits on a
/// whole-clip decode.
#[test]
fn a_codec_one_shot_streams_from_its_start() {
    let (mut h, fake, mixer) = host();
    let key = clip_key(TAG, 0, 0);
    let mut runs = vec![vec![500i16; (RATE / 10 * 2) as usize]; 30];
    runs[0].fill(i16::MIN);
    runs[1].fill(i16::MAX);
    fake.set(key, Answer::StereoChunks(runs));
    fake.codec(key);
    fixture_event(&mut h, &started(handle(1), (0, 0), 0));
    let v = h.voices()[0];
    assert_eq!((v.kind, v.looping), (FeedKind::Stream, None));
    assert_eq!(*fake.asked.lock().unwrap(), [key], "streamed, not decoded whole");
    let mut out = vec![0.0; (RATE / 5 * 2) as usize];
    lock(&mixer).render(&mut out);
    assert!(out.iter().all(|&sample| sample == 0.0), "the first routing frame has not arrived");
    let id = audio::StreamId::from_raw(v.voice.unwrap());
    assert_eq!(lock(&mixer).stream(id).unwrap().packet_playhead(), Some((PacketId(1), 0)));
    h.frame(&scene(0));
    assert_eq!(h.voice(handle(1)).unwrap().volume_mb, 0);
    let streams = lock(&mixer).stream_count();
    let buffers = lock(&mixer).buffer_count();
    assert_eq!((streams, buffers), (1, 0));
    assert_eq!(h.feed_counters().streamed_chunks, 10);
    lock(&mixer).render(&mut out);
    let split = (RATE / 10 * 2) as usize;
    assert!(out[..split].iter().all(|&sample| sample == -1.0));
    assert!(out[split..].iter().all(|&sample| sample == f32::from(i16::MAX) / 32768.0));
}

#[test]
fn a_codec_one_shot_renders_its_unqueued_tail_after_the_table_end() {
    let (mut h, fake, mixer) = host();
    let key = clip_key(TAG, 0, 0);
    let mut runs = vec![vec![4096; (RATE / 10) as usize]; 12];
    runs.last_mut().unwrap().fill(8192);
    fake.set(key, Answer::Chunks(runs));
    fake.codec(key);
    let voice = handle(1);
    fixture_event(&mut h, &started(voice, (0, 0), 0));
    // Both events can arrive before the first scene frame.
    h.event(&TableEvent::Ended { handle: voice, reason: Reason::PlayedOut, tick: 0 });
    h.frame(&scene(0));
    assert_eq!(h.feed_counters().streamed_chunks, 10);
    let mut out = vec![0.0; (RATE / 10 * 2) as usize];
    for chunk in 0..12 {
        lock(&mixer).render(&mut out);
        let expected = if chunk == 11 { 0.25 } else { 0.125 };
        assert!(out.iter().all(|&sample| sample == expected), "chunk {chunk}");
        h.frame(&scene(3 * (chunk + 1)));
    }
    assert_eq!(h.feed_counters().streamed_chunks, 12);
    assert_eq!((h.held(), lock(&mixer).stream_count()), (0, 0));
}

#[test]
fn an_explicit_end_cuts_a_codec_one_shot_before_eof() {
    let (mut h, fake, mixer) = host();
    let key = clip_key(TAG, 0, 0);
    fake.set(key, Answer::Chunks(vec![vec![4096; (RATE / 10) as usize]; 12]));
    fake.codec(key);
    let voice = handle(1);
    fixture_event(&mut h, &started(voice, (0, 0), 0));
    h.frame(&scene(0));
    h.event(&TableEvent::Ended { handle: voice, reason: Reason::Faded, tick: 3 });
    h.frame(&scene(3));
    assert_eq!((h.held(), lock(&mixer).stream_count()), (0, 0));
    assert_eq!(h.feed_counters().streamed_chunks, 10);
}

/// `audio.voices` names why a voice sits at -10000 mB.
#[test]
fn a_voice_at_the_floor_says_why() {
    let (mut h, fake, _) = host();
    fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(1000)));
    // No channel gain: the frame gave none.
    h.event(&started(handle(1), (0, 0), 0));
    // A world sound nobody hears.
    let mut world = started(handle(2), (0, 0), 0);
    if let TableEvent::Started { source, .. } = &mut world {
        *source = world_at(0.0, 0.0, 5.0);
    }
    fixture_event(&mut h, &world);
    // A stop whose fade has run out, and one still sounding.
    fixture_event(&mut h, &started(handle(3), (0, 0), 0));
    h.event(&TableEvent::Stopped { handle: handle(3), fade_ticks: 3, tick: 0 });
    fixture_event(&mut h, &started(handle(4), (0, 0), 0));
    h.frame(&scene(3));
    let voices = h.voices();
    let of = |n: u32| voices.iter().find(|v| v.handle == handle(n).raw()).unwrap().silent;
    assert_eq!(
        [of(1), of(2), of(3), of(4)],
        [Some(SILENT_NO_LEVEL), Some(SILENT_NO_LISTENER), Some(SILENT_FADED), None]
    );
    assert_eq!(h.voice(handle(4)).unwrap().volume_mb, 0);
}

#[test]
fn the_environment_sets_the_mixers_reverb_once() {
    let (mut h, _fake, mixer) = host();
    assert!(lock(&mixer).reverb().is_none(), "no environment, no reverb: bin 10 has nowhere to go");
    let mut record = [0u32; 14];
    let fields = [(2, -10.0f32), (3, -20.0), (4, 1.0), (5, 2.5), (6, 0.8), (7, -30.0), (8, 0.01), (9, -20.0), (10, 0.02), (11, 1.0), (12, 0.5), (13, 5000.0)];
    for (i, v) in fields {
        record[i] = v.to_bits();
    }
    let words = crate::sim_sound::reverb::words(&record, 0.0);
    h.environment(words);
    let env = *lock(&mixer).reverb().expect("the reverb is on");
    assert_eq!((env.room, env.room_hf, env.decay_time), (-1000, -2000, 2.5));
    assert_eq!((env.diffusion, env.density), (100.0, 50.0));
    // The same environment again leaves the running reverb (and its tail) alone.
    h.environment(words);
    assert_eq!(lock(&mixer).reverb(), Some(&env));
}

#[test]
fn a_cache_request_reads_the_sounds_clip_ahead_and_plays_nothing() {
    let (mut h, fake, _) = host();
    h.prefetch(TAG, 0, 0);
    assert_eq!(*fake.prefetched.lock().unwrap(), [clip_key(TAG, 0, 0)]);
    assert!(fake.asked.lock().unwrap().is_empty(), "nothing is asked for yet");
    assert!(h.voices().is_empty());
    assert!(h.counters().contains(&("feed.prefetched", 1)));
}

mod pad {
    use super::*;
    use sim_sound::class::{GAME_EVENT, UI, WEAPON_FIRE};

    const UNIT: u32 = 0x1234_0007;
    const FOOTSTEP: u8 = 18;

    /// Start a sound of `class` on `object`, run one frame with `players`
    /// local players whose unit is [`UNIT`], and name its output.
    fn output(class: u8, object: Option<u32>, players: u8) -> (&'static str, audio::VoiceOutput) {
        let (mut h, fake, mixer) = host();
        h.set_pad(Some(true));
        fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
        let mut e = started(handle(1), (0, 0), 0);
        if let TableEvent::Started { class: c, object: o, .. } = &mut e {
            (*c, *o) = (class, object);
        }
        h.event(&e);
        let mut frame = scene(0);
        frame.local_objects = vec![UNIT];
        frame.local_players = players;
        h.frame(&frame);
        let Plays::Buffer(id) = h.voices[&handle(1).raw()].plays else { panic!("a buffer") };
        let actual = lock(&mixer).buffer(id).unwrap().params().output;
        (h.voices().remove(0).output, actual)
    }

    #[test]
    fn an_owned_footstep_plays_on_the_pad() {
        assert_eq!(output(FOOTSTEP, Some(UNIT), 1), ("side", audio::VoiceOutput::Side));
    }

    #[test]
    fn an_owned_weapon_shot_stays_on_main() {
        assert_eq!(output(WEAPON_FIRE, Some(UNIT), 1), ("main", audio::VoiceOutput::Main));
    }

    #[test]
    fn menu_intro_and_loop_stay_on_main_but_event_cues_reach_the_pad() {
        assert_eq!(output(GAME_EVENT, None, 1), ("side", audio::VoiceOutput::Side));
        for exclusive in [true, false] {
            let (mut h, fake, mixer) = host();
            h.set_pad(Some(exclusive));
            let run = vec![500i16; (RATE / 10) as usize];
            for (i, previous) in [(0, None), (1, Some(handle(1)))] {
                let tick = i as u32 * 6;
                let id = handle(i as u32 + 1);
                fake.set(clip_key(TAG, 0, i), Answer::Chunks(vec![run.clone(); 2]));
                let mut e = on_track(started(id, (0, i), tick), previous);
                if let TableEvent::Started { class, .. } = &mut e {
                    *class = GAME_EVENT;
                }
                fixture_event(&mut h, &e);
                if let Some(handle) = previous {
                    h.event(&TableEvent::Ended { handle, reason: Reason::PlayedOut, tick });
                }
                h.frame(&scene(tick));
                assert_eq!(h.voices()[0].output, "main");
                let mut main = vec![0.0; (RATE / 5 * 2) as usize];
                let mut side = vec![0.0; main.len()];
                lock(&mixer).render_split(&mut main, Some(&mut side));
                assert!(main.iter().any(|&v| v != 0.0));
                assert!(side.iter().all(|&v| v == 0.0));
            }
        }
    }

    #[test]
    fn an_unowned_ui_sound_plays_on_the_pad() {
        assert_eq!(output(UI, None, 1), ("side", audio::VoiceOutput::Side));
        assert_eq!(output(UI, Some(0x1234_0099), 1), ("side", audio::VoiceOutput::Side));
    }

    #[test]
    fn two_local_players_keep_everything_on_main() {
        assert_eq!(output(FOOTSTEP, Some(UNIT), 2), ("main", audio::VoiceOutput::Main));
        assert_eq!(output(UI, None, 2), ("main", audio::VoiceOutput::Main));
    }

    #[test]
    fn a_non_exclusive_pad_plays_on_both() {
        let (mut h, fake, _) = host();
        h.set_pad(Some(false));
        fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
        let mut e = started(handle(1), (0, 0), 0);
        if let TableEvent::Started { class, object, .. } = &mut e {
            (*class, *object) = (FOOTSTEP, Some(UNIT));
        }
        h.event(&e);
        let mut frame = scene(0);
        frame.local_objects = vec![UNIT];
        h.frame(&frame);
        assert_eq!(h.voices()[0].output, "both");
    }

    #[test]
    fn with_the_pad_off_nothing_moves() {
        let (mut h, fake, _) = host();
        fake.set(clip_key(TAG, 0, 0), Answer::Ready(clip(100)));
        let mut e = started(handle(1), (0, 0), 0);
        if let TableEvent::Started { class, .. } = &mut e {
            *class = UI;
        }
        h.event(&e);
        h.frame(&scene(0));
        assert_eq!(h.voices()[0].output, "main");
    }
}
