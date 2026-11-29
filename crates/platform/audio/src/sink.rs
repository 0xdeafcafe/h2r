//! Device-independent host output plumbing: a lock-free ring buffer, the
//! [`AudioSink`] trait the game thread feeds, a headless [`NullSink`] and the
//! [`Pump`] that renders the [`Mixer`] ahead of the device to a latency target.
//!
//! Threading model: the game thread owns the `Mixer` outright and calls
//! [`Pump::pump`] once per frame (or from a dedicated audio-feed thread). The
//! device callback only drains the ring ([`Consumer::read`]); it never locks,
//! allocates or touches the mixer, so there is no priority inversion.
//!
//! All sample data is interleaved `f32` at the sink's sample rate: stereo,
//! or for a sink with object slots ([`AudioSink::object_slots`]) the wide
//! frames of [`crate::objects`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::Mixer;

/// Default latency target in milliseconds of queued audio.
pub const DEFAULT_TARGET_LATENCY_MS: u32 = 40;

struct Shared {
    /// `f32` bits. Length is a power of two, in samples (`channels` per
    /// frame).
    data: Box<[AtomicU32]>,
    mask: usize,
    channels: usize,
    /// Total samples ever written / read (monotonic, wrapping arithmetic).
    head: AtomicUsize,
    tail: AtomicUsize,
    primed: AtomicU64, // 0 until the producer first writes
    underruns: AtomicU64,
    underrun_frames: AtomicU64,
    played_frames: AtomicU64,
}

/// Counters read by the game thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SinkStats {
    /// Device callbacks that ran short of data after playback began.
    pub underruns: u64,
    /// Total frames of silence substituted for missing data.
    pub underrun_frames: u64,
    /// Frames handed to the device (data and silence).
    pub played_frames: u64,
}

/// Producer half (game thread). Not `Clone`: single producer.
pub struct Producer(Arc<Shared>);
/// Consumer half (device callback). Not `Clone`: single consumer.
pub struct Consumer(Arc<Shared>);

/// Creates a ring holding at least `min_frames` stereo frames.
pub fn ring(min_frames: usize) -> (Producer, Consumer) {
    ring_with(min_frames, 2)
}

/// Creates a ring holding at least `min_frames` frames of `channels`
/// interleaved samples. Reads and writes move whole frames.
pub fn ring_with(min_frames: usize, channels: usize) -> (Producer, Consumer) {
    let channels = channels.max(1);
    let samples = (min_frames.max(1) * channels).next_power_of_two();
    let shared = Arc::new(Shared {
        data: (0..samples).map(|_| AtomicU32::new(0)).collect(),
        mask: samples - 1,
        channels,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        primed: AtomicU64::new(0),
        underruns: AtomicU64::new(0),
        underrun_frames: AtomicU64::new(0),
        played_frames: AtomicU64::new(0),
    });
    (Producer(Arc::clone(&shared)), Consumer(shared))
}

impl Producer {
    /// Ring capacity in frames.
    pub fn capacity_frames(&self) -> usize {
        (self.0.mask + 1) / self.0.channels
    }

    /// Samples per frame.
    pub fn channels(&self) -> usize {
        self.0.channels
    }

    /// Frames currently queued.
    pub fn queued_frames(&self) -> usize {
        let h = self.0.head.load(Ordering::Relaxed);
        let t = self.0.tail.load(Ordering::Acquire);
        h.wrapping_sub(t) / self.0.channels
    }

    pub fn free_frames(&self) -> usize {
        self.capacity_frames() - self.queued_frames()
    }

    /// Writes as many whole frames of `samples` as fit; returns frames written.
    pub fn write(&mut self, samples: &[f32]) -> usize {
        let s = &*self.0;
        let h = s.head.load(Ordering::Relaxed);
        let t = s.tail.load(Ordering::Acquire);
        let free = self.capacity_frames() * s.channels - h.wrapping_sub(t);
        let n = samples.len().min(free) / s.channels * s.channels;
        for (i, v) in samples[..n].iter().enumerate() {
            s.data[h.wrapping_add(i) & s.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        if n > 0 {
            s.primed.store(1, Ordering::Relaxed);
        }
        s.head.store(h.wrapping_add(n), Ordering::Release);
        n / s.channels
    }

    pub fn stats(&self) -> SinkStats {
        self.0.stats()
    }
}

impl Shared {
    fn stats(&self) -> SinkStats {
        SinkStats {
            underruns: self.underruns.load(Ordering::Relaxed),
            underrun_frames: self.underrun_frames.load(Ordering::Relaxed),
            played_frames: self.played_frames.load(Ordering::Relaxed),
        }
    }
}

impl Consumer {
    /// Frames currently queued.
    pub fn queued_frames(&self) -> usize {
        let h = self.0.head.load(Ordering::Acquire);
        let t = self.0.tail.load(Ordering::Relaxed);
        h.wrapping_sub(t) / self.0.channels
    }

    /// Samples per frame.
    pub fn channels(&self) -> usize {
        self.0.channels
    }

    /// Fills `out` (interleaved frames) from the ring; any shortfall is
    /// silence. After the first write, a shortfall counts as one underrun.
    /// Real-time safe: no locks, no allocation.
    pub fn read(&mut self, out: &mut [f32]) {
        let short = self.copy_out(out);
        self.account(out.len() / self.0.channels, short);
    }

    /// Plays `frames` frames through `scratch`-sized chunks, calling `f` with
    /// each filled chunk (interleaved stereo, silence past the data). The
    /// whole request counts as one callback for the statistics, however many
    /// chunks it takes. Real-time safe as long as `f` is.
    pub fn drain(&mut self, frames: usize, scratch: &mut [f32], mut f: impl FnMut(&[f32])) {
        let ch = self.0.channels;
        let chunk = (scratch.len() / ch).max(1) * ch;
        let mut left = frames * ch;
        let mut short = 0;
        while left > 0 {
            let n = left.min(chunk).min(scratch.len() / ch * ch);
            if n < ch {
                break;
            }
            let out = &mut scratch[..n];
            short += self.copy_out(out);
            f(out);
            left -= n;
        }
        self.account(frames, short);
    }

    /// Copies what is queued into `out`, zero-fills the rest and returns the
    /// number of samples that were missing.
    fn copy_out(&mut self, out: &mut [f32]) -> usize {
        let s = &*self.0;
        let t = s.tail.load(Ordering::Relaxed);
        let h = s.head.load(Ordering::Acquire);
        let want = out.len() / s.channels * s.channels;
        let n = want.min(h.wrapping_sub(t)) / s.channels * s.channels;
        for (i, slot) in out[..n].iter_mut().enumerate() {
            *slot = f32::from_bits(s.data[t.wrapping_add(i) & s.mask].load(Ordering::Relaxed));
        }
        out[n..].fill(0.0);
        s.tail.store(t.wrapping_add(n), Ordering::Release);
        want - n
    }

    fn account(&self, frames: usize, short_samples: usize) {
        let s = &*self.0;
        s.played_frames.fetch_add(frames as u64, Ordering::Relaxed);
        if short_samples > 0 && s.primed.load(Ordering::Relaxed) != 0 {
            s.underruns.fetch_add(1, Ordering::Relaxed);
            s.underrun_frames
                .fetch_add((short_samples / s.channels) as u64, Ordering::Relaxed);
        }
    }

    pub fn stats(&self) -> SinkStats {
        self.0.stats()
    }
}

/// Where the game thread sends mixed audio.
pub trait AudioSink {
    /// Current device rate in Hz. May change after a device change; the
    /// [`Pump`] follows it.
    fn sample_rate(&self) -> u32;
    /// Frames queued but not yet consumed by the device.
    fn queued_frames(&self) -> usize;
    /// Frames of room left.
    fn free_frames(&self) -> usize;
    /// Queues interleaved frames (stereo, or [`crate::objects::frame_width`]
    /// of [`object_slots`](Self::object_slots) wide); returns frames
    /// accepted.
    fn write(&mut self, samples: &[f32]) -> usize;
    fn stats(&self) -> SinkStats;
    /// Object slots each frame carries after the stereo bed: 0 (the
    /// default) for a stereo sink; more for one that renders positioned
    /// sound itself (`spatial_out`). The writer mixes to match.
    fn object_slots(&self) -> usize {
        0
    }
    /// Called once per pump so a sink can service device changes. Default: nothing.
    fn maintain(&mut self) {}
    /// Whether a device is playing what is written. A sink that lost its
    /// device (unplugged, and not yet back) says false, so a caller with a
    /// fallback can mix elsewhere. Default: true.
    fn connected(&self) -> bool {
        true
    }
}

impl<T: AudioSink + ?Sized> AudioSink for Box<T> {
    fn sample_rate(&self) -> u32 {
        (**self).sample_rate()
    }
    fn queued_frames(&self) -> usize {
        (**self).queued_frames()
    }
    fn free_frames(&self) -> usize {
        (**self).free_frames()
    }
    fn write(&mut self, samples: &[f32]) -> usize {
        (**self).write(samples)
    }
    fn stats(&self) -> SinkStats {
        (**self).stats()
    }
    fn object_slots(&self) -> usize {
        (**self).object_slots()
    }
    fn maintain(&mut self) {
        (**self).maintain()
    }
    fn connected(&self) -> bool {
        (**self).connected()
    }
}

/// Headless sink for tests and CI. Time only advances when the test calls
/// [`NullSink::advance`], which plays the ring exactly like a device
/// callback would, keeping everything deterministic.
pub struct NullSink {
    rate: u32,
    slots: usize,
    prod: Producer,
    cons: Consumer,
    /// Everything "played", if capture is on.
    captured: Option<Vec<f32>>,
}

impl NullSink {
    pub fn new(rate: u32, capacity_frames: usize) -> Self {
        Self::with_objects(rate, capacity_frames, 0)
    }

    /// A sink taking `slots` object slots a frame (see
    /// [`AudioSink::object_slots`]), as a spatial output does.
    pub fn with_objects(rate: u32, capacity_frames: usize, slots: usize) -> Self {
        let (prod, cons) = ring_with(capacity_frames, crate::objects::frame_width(slots));
        Self {
            rate,
            slots,
            prod,
            cons,
            captured: None,
        }
    }

    /// Keep every played sample (including substituted silence) for inspection.
    pub fn capture(mut self) -> Self {
        self.captured = Some(Vec::new());
        self
    }

    /// Plays `frames` frames as the device would.
    pub fn advance(&mut self, frames: usize) {
        let mut buf = vec![0.0; frames * self.cons.channels()];
        self.cons.read(&mut buf);
        if let Some(c) = &mut self.captured {
            c.extend_from_slice(&buf);
        }
    }

    pub fn captured(&self) -> &[f32] {
        self.captured.as_deref().unwrap_or(&[])
    }

    /// Changes the pretend device rate (simulates a device switch).
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
    }
}

impl AudioSink for NullSink {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn queued_frames(&self) -> usize {
        self.prod.queued_frames()
    }
    fn free_frames(&self) -> usize {
        self.prod.free_frames()
    }
    fn write(&mut self, samples: &[f32]) -> usize {
        self.prod.write(samples)
    }
    fn stats(&self) -> SinkStats {
        self.prod.stats()
    }
    fn object_slots(&self) -> usize {
        self.slots
    }
}

/// Renders a [`Mixer`] into an [`AudioSink`], keeping the queue topped up to
/// a latency target. Stereo only: a sink with object slots is fed by
/// DirectSound's logical output (`dsound::Output`), which mixes wide.
pub struct Pump {
    target_frames_ms: u32,
    scratch: Vec<f32>,
}

impl Pump {
    pub fn new(target_latency_ms: u32) -> Self {
        Self {
            target_frames_ms: target_latency_ms.max(1),
            scratch: Vec::new(),
        }
    }

    pub fn target_latency_ms(&self) -> u32 {
        self.target_frames_ms
    }

    /// Renders enough audio to bring the queue up to the target, switching the
    /// mixer to the sink's rate first if the device changed. Returns frames
    /// rendered. Call at least every `target_latency_ms` (a 60 Hz game frame
    /// is fine with the default 40 ms).
    pub fn pump(&mut self, mixer: &mut Mixer, sink: &mut dyn AudioSink) -> usize {
        self.pump_split(mixer, sink, None)
    }

    /// [`Pump::pump`] with a side output ([`Mixer::render_split`]): `side`
    /// is overwritten with the side mix of the frames rendered (interleaved
    /// stereo at the sink's rate, clamped), whether or not the sink took
    /// them all. With `None` every voice plays on the sink.
    pub fn pump_split(
        &mut self,
        mixer: &mut Mixer,
        sink: &mut dyn AudioSink,
        side: Option<&mut Vec<f32>>,
    ) -> usize {
        sink.maintain();
        let rate = sink.sample_rate();
        if mixer.sample_rate() != rate {
            mixer.set_sample_rate(rate);
        }
        let target = (u64::from(rate) * u64::from(self.target_frames_ms) / 1000) as usize;
        let want = target
            .saturating_sub(sink.queued_frames())
            .min(sink.free_frames());
        if want == 0 {
            if let Some(side) = side {
                side.clear();
            }
            return 0;
        }
        self.scratch.resize(want * 2, 0.0);
        match side {
            Some(side) => {
                side.resize(want * 2, 0.0);
                mixer.render_split(&mut self.scratch, Some(side));
                for v in side.iter_mut() {
                    *v = v.clamp(-1.0, 1.0);
                }
            }
            None => mixer.render(&mut self.scratch),
        }
        // Clamp here so every sink gets device-ready samples.
        for v in &mut self.scratch {
            *v = v.clamp(-1.0, 1.0);
        }
        sink.write(&self.scratch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SoundBuffer, WaveFormat};

    #[test]
    fn ring_roundtrip_and_wrap() {
        let (mut p, mut c) = ring(4); // 8 samples
        assert_eq!(p.capacity_frames(), 4);
        for round in 0..10 {
            let v = round as f32;
            assert_eq!(p.write(&[v, -v, v + 0.5, -v - 0.5, v, v, 0.0]), 3); // odd tail dropped
            let mut out = [9.0; 6];
            c.read(&mut out);
            assert_eq!(out, [v, -v, v + 0.5, -v - 0.5, v, v]);
        }
        assert_eq!(c.stats().underruns, 0);
    }

    #[test]
    fn a_wide_ring_moves_whole_frames_across_the_wrap() {
        // 6 channels in a 32-sample ring: 5 frames, which do not divide it.
        let (mut p, mut c) = ring_with(4, 6);
        assert_eq!((p.capacity_frames(), p.channels(), c.channels()), (5, 6, 6));
        for round in 0..13 {
            let frames: Vec<f32> = (0..18).map(|i| (round * 100 + i) as f32).collect();
            // Three frames and a partial one: the partial one is refused.
            assert_eq!(p.write(&[frames.as_slice(), &[1.0, 2.0]].concat()), 3);
            assert_eq!((p.queued_frames(), p.free_frames()), (3, 2));
            let mut out = [9.0; 18];
            c.read(&mut out);
            assert_eq!(out.as_slice(), frames.as_slice(), "round {round}");
        }
        // Full: only what fits, in whole frames.
        assert_eq!(p.write(&[0.5; 60]), 5);
        let mut out = [9.0; 36];
        c.read(&mut out);
        assert!(out[..30].iter().all(|v| *v == 0.5) && out[30..].iter().all(|v| *v == 0.0));
        assert_eq!((c.stats().underruns, c.stats().underrun_frames), (1, 1));
    }

    #[test]
    fn full_ring_rejects() {
        let (mut p, mut c) = ring(2);
        assert_eq!(p.write(&[1.0; 8]), 2);
        assert_eq!(p.free_frames(), 0);
        assert_eq!(p.write(&[1.0; 2]), 0);
        let mut out = [0.0; 2];
        c.read(&mut out);
        assert_eq!(p.free_frames(), 1);
    }

    #[test]
    fn underrun_fills_silence_and_counts() {
        let (mut p, mut c) = ring(16);
        let mut out = [5.0; 8];
        c.read(&mut out); // before first write: silence, not counted
        assert_eq!(out, [0.0; 8]);
        assert_eq!(c.stats().underruns, 0);
        p.write(&[0.25; 4]);
        let mut out = [5.0; 8];
        c.read(&mut out);
        assert_eq!(out, [0.25, 0.25, 0.25, 0.25, 0.0, 0.0, 0.0, 0.0]);
        let s = c.stats();
        assert_eq!((s.underruns, s.underrun_frames), (1, 2));
        let mut out = [5.0; 4];
        c.read(&mut out);
        assert_eq!(c.stats().underruns, 2);
        assert_eq!(c.stats().played_frames, 4 + 4 + 2);
    }

    #[test]
    fn threaded_stream_is_lossless_and_ordered() {
        let (mut p, mut c) = ring(64);
        let total = 200_000usize;
        let prod = std::thread::spawn(move || {
            let mut i = 0usize;
            while i < total {
                let n = 16.min(total - i);
                let chunk: Vec<f32> = (i..i + n).flat_map(|k| [k as f32, -(k as f32)]).collect();
                let w = p.write(&chunk);
                i += w;
                if w == 0 {
                    std::thread::yield_now();
                }
            }
        });
        let mut next = 0usize;
        let mut buf = [0.0f32; 24];
        while next < total {
            let q = c.queued_frames().min(12);
            if q == 0 {
                std::thread::yield_now();
                continue;
            }
            c.read(&mut buf[..q * 2]);
            for f in 0..q {
                assert_eq!(buf[f * 2], next as f32);
                assert_eq!(buf[f * 2 + 1], -(next as f32));
                next += 1;
            }
        }
        prod.join().unwrap();
    }

    fn tone_mixer(rate: u32) -> Mixer {
        let mut m = Mixer::new(rate);
        let bytes: Vec<u8> = (0..rate).flat_map(|_| 8192i16.to_le_bytes()).collect();
        let id = m.add_buffer(
            SoundBuffer::from_data(WaveFormat::pcm16(1, rate).unwrap(), bytes).unwrap(),
        );
        m.buffer_mut(id).unwrap().play(true);
        m
    }

    #[test]
    fn pump_holds_latency_target_without_underruns() {
        let mut m = tone_mixer(48_000);
        let mut sink = NullSink::new(48_000, 8192);
        let mut pump = Pump::new(40);
        // 60 Hz game frames; the device consumes 800 frames per tick.
        let mut max_q = 0;
        for _ in 0..600 {
            pump.pump(&mut m, &mut sink);
            max_q = max_q.max(sink.queued_frames());
            sink.advance(800);
        }
        assert_eq!(max_q, 1920); // 40 ms at 48 kHz
        let s = sink.stats();
        assert_eq!(s.underruns, 0);
        assert_eq!(s.played_frames, 600 * 800);
    }

    #[test]
    fn stalled_game_thread_underruns_then_recovers() {
        let mut m = tone_mixer(48_000);
        let mut sink = NullSink::new(48_000, 8192).capture();
        let mut pump = Pump::new(40);
        pump.pump(&mut m, &mut sink);
        sink.advance(1920); // drains the queue exactly
        assert_eq!(sink.stats().underruns, 0);
        sink.advance(480); // game stalled
        assert_eq!(sink.stats().underruns, 1);
        assert_eq!(sink.stats().underrun_frames, 480);
        pump.pump(&mut m, &mut sink);
        sink.advance(100);
        let c = sink.captured();
        assert!(c[1920 * 2..(1920 + 480) * 2].iter().all(|&v| v == 0.0));
        assert!(c[(1920 + 480) * 2] > 0.0);
    }

    #[test]
    fn pump_follows_device_rate_change() {
        let mut m = tone_mixer(48_000);
        let mut sink = NullSink::new(48_000, 8192);
        let mut pump = Pump::new(40);
        pump.pump(&mut m, &mut sink);
        sink.advance(1920);
        sink.set_rate(44_100);
        pump.pump(&mut m, &mut sink);
        assert_eq!(m.sample_rate(), 44_100);
        assert_eq!(sink.queued_frames(), 1764);
    }

    #[test]
    fn pump_clamps_output() {
        let mut m = Mixer::new(8000);
        for _ in 0..4 {
            let bytes: Vec<u8> = (0..8000).flat_map(|_| 30000i16.to_le_bytes()).collect();
            let id = m.add_buffer(
                SoundBuffer::from_data(WaveFormat::pcm16(1, 8000).unwrap(), bytes).unwrap(),
            );
            m.buffer_mut(id).unwrap().play(true);
        }
        let mut sink = NullSink::new(8000, 1024).capture();
        Pump::new(40).pump(&mut m, &mut sink);
        sink.advance(320);
        assert!(sink.captured().iter().all(|&v| v == 1.0));
    }

    #[test]
    fn pump_split_fills_the_side_output_for_the_frames_it_renders() {
        let mut m = Mixer::new(8000);
        let bytes: Vec<u8> = (0..8000).flat_map(|_| 8192i16.to_le_bytes()).collect();
        let id = m.add_buffer(
            SoundBuffer::from_data(WaveFormat::pcm16(1, 8000).unwrap(), bytes).unwrap(),
        );
        let b = m.buffer_mut(id).unwrap();
        b.play(true);
        // Routed to the side output only.
        b.set_output(crate::VoiceOutput::Side);
        let mut sink = NullSink::new(8000, 4096).capture();
        let mut side = Vec::new();
        let n = Pump::new(40).pump_split(&mut m, &mut sink, Some(&mut side));
        assert_eq!(n, 320);
        assert_eq!(side.len(), 2 * 320);
        assert!(side.iter().all(|&v| v > 0.2), "the tone is on the side mix");
        // The queue is at its target, so nothing is wanted: the side block
        // is empty, not stale.
        assert_eq!(Pump::new(40).pump_split(&mut m, &mut sink, Some(&mut side)), 0);
        assert!(side.is_empty());
        sink.advance(320);
        assert!(sink.captured().iter().all(|&v| v == 0.0), "and not on the main mix");
    }

    #[test]
    fn boxed_sinks_forward_and_connect_by_default() {
        let mut b: Box<dyn AudioSink> = Box::new(NullSink::new(8000, 16));
        assert!(b.connected());
        assert_eq!(b.write(&[0.5; 4]), 2);
        assert_eq!((b.queued_frames(), b.sample_rate()), (2, 8000));
    }

    #[test]
    fn drain_chunks_but_counts_one_callback() {
        let (mut p, mut c) = ring(64);
        let data: Vec<f32> = (0..20).map(|v| v as f32 + 1.0).collect(); // 10 frames
        assert_eq!(p.write(&data), 10);
        let mut scratch = [0.0f32; 8]; // 4-frame chunks
        let mut out = Vec::new();
        c.drain(25, &mut scratch, |chunk| out.extend_from_slice(chunk));
        assert_eq!(out.len(), 50);
        assert_eq!(&out[..20], &data[..]);
        assert!(out[20..].iter().all(|&v| v == 0.0));
        let s = c.stats();
        assert_eq!((s.played_frames, s.underruns, s.underrun_frames), (25, 1, 15));
    }
}
