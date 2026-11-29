//! Host output through AVAudioEngine on macOS, rendering the mixer's
//! spatial objects with the system's spatial audio.
//!
//! The sink takes the wide frames of [`crate::objects`]: the stereo bed and
//! [`MAX_OBJECTS`] object slots. The graph:
//!
//! ```text
//!  ring ─┬─ bed source node (stereo) ──────────────────────┐
//!        └─ slot k source node (mono) ─ environment node ──┴─ main mixer ─ output
//! ```
//!
//! - The bed (music, UI, first-person sounds, the reverb, anything past the
//!   last slot) goes straight to the main mixer: it stays put when the head
//!   turns, and on a multichannel device it plays on the front pair.
//! - Each slot is a mono `AVAudioSourceNode` in an `AVAudioEnvironmentNode`:
//!   rendering algorithm `.auto` (personalised, head-tracked spatial audio
//!   on AirPods; the built-in speakers' virtualiser; a speaker layout),
//!   output type `.auto`, listener head tracking on where the OS has it.
//!   The listener sits at the origin facing -z; a slot sits at its in-band
//!   direction, [`RADIUS`] away. The mixer has applied distance, cone and
//!   volume already, so the environment's distance attenuation and reverb
//!   are off.
//! - On a device with more than two channels the environment node renders
//!   to a speaker layout for that count and the main mixer runs at the
//!   device's layout.
//!
//! Every source node's render block reads the one ring through a short
//! history keyed by the render cycle's sample time, so the bed and the
//! slots play the same frames in the same cycle whatever order the engine
//! pulls them in. The output thread ([`AudioSink::maintain`]) moves each
//! slot's node to the direction its last rendered frame carried. When the
//! engine stops (a device or format change) it is rebuilt, at most once a
//! second.

use std::cell::UnsafeCell;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::{AllocAnyThread, sel};
use objc2_avf_audio::{
    AVAudio3DMixing, AVAudio3DMixingPointSourceInHeadMode, AVAudio3DMixingRenderingAlgorithm,
    AVAudio3DMixingSourceMode, AVAudio3DPoint, AVAudio3DVectorOrientation, AVAudioChannelLayout,
    AVAudioEngine, AVAudioEnvironmentNode, AVAudioEnvironmentOutputType, AVAudioFormat,
    AVAudioFrameCount, AVAudioSourceNode,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioChannelLayoutTag, AudioTimeStamp, AudioTimeStampFlags,
    kAudioChannelLayoutTag_AudioUnit_4, kAudioChannelLayoutTag_AudioUnit_5_0,
    kAudioChannelLayoutTag_AudioUnit_6_0, kAudioChannelLayoutTag_AudioUnit_7_0,
    kAudioChannelLayoutTag_DiscreteInOrder,
};

use crate::objects::{self, AHEAD, BED_CHANNELS, MAX_OBJECTS, OBJECT_CHANNELS};
use crate::output::OutputError;
use crate::sink::{AudioSink, Consumer, Producer, SinkStats, ring_with};

/// How far from the listener a slot's node is placed, in metres. The
/// environment's distance model is flat (reference distance this, rolloff
/// 0), so this only keeps the renderer out of the listener's head.
pub const RADIUS: f32 = 1.0;

/// Frames of history the render blocks share: more than any IO cycle.
const HISTORY: usize = 8192;

/// The ring between the writer and the render blocks, in frames (~0.34 s
/// at 48 kHz, as `DeviceSink`'s).
const RING_FRAMES: usize = 16384;

/// Which source node a render block serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Bed,
    Object(usize),
}

impl Node {
    fn index(self) -> usize {
        match self {
            Node::Bed => 0,
            Node::Object(k) => 1 + k,
        }
    }
}

/// What the render blocks share: the ring's consumer and the history, held
/// by whichever block is running (they all run on the engine's IO thread;
/// a block that finds it held plays silence rather than wait).
struct Render {
    busy: AtomicBool,
    inner: UnsafeCell<History>,
    /// Each slot's direction at the last frame rendered, `f32` bits.
    directions: Box<[[AtomicU32; 3]]>,
    /// The engine was rebuilt: its sample times start over.
    rebase: AtomicBool,
}

// SAFETY: `inner` is only reached by the holder of `busy` (an acquire
// swap); everything else is atomic.
unsafe impl Sync for Render {}

/// The last [`HISTORY`] frames pulled from the ring, by absolute frame.
struct History {
    cons: Consumer,
    width: usize,
    frames: Box<[f32]>,
    scratch: Box<[f32]>,
    /// Frames `start..end` are held.
    start: u64,
    end: u64,
    /// Render sample time minus frame index, once known.
    origin: Option<i64>,
    /// Per node, the next frame when sample times are missing.
    cursors: Vec<u64>,
}

impl History {
    fn new(cons: Consumer, slots: usize) -> Self {
        let width = objects::frame_width(slots);
        Self {
            cons,
            width,
            frames: vec![0.0; HISTORY * width].into_boxed_slice(),
            scratch: vec![0.0; HISTORY * width].into_boxed_slice(),
            start: 0,
            end: 0,
            origin: None,
            cursors: vec![0; 1 + slots],
        }
    }

    /// The first frame `node` plays this cycle, `n` frames long. With a
    /// sample time, every node of a cycle gets the same frame; a cycle the
    /// engine skipped, or a clock that jumped, re-bases so that nothing
    /// is consumed for time that never played.
    fn locate(&mut self, node: Node, ts: &AudioTimeStamp, n: usize) -> u64 {
        let f = if ts.mFlags.contains(AudioTimeStampFlags::SampleTimeValid) {
            let t = ts.mSampleTime as i64;
            let origin = *self.origin.get_or_insert(t - self.end as i64);
            let f = t - origin;
            if f > self.end as i64 || f < self.start as i64 {
                self.origin = Some(t - self.end as i64);
                self.end
            } else {
                f as u64
            }
        } else {
            self.cursors[node.index()].clamp(self.start, self.end)
        };
        self.cursors[node.index()] = f + n as u64;
        f
    }

    /// Pulls from the ring until frame `to` is held (a shortfall is
    /// silence, counted as an underrun by the ring).
    fn fill_to(&mut self, to: u64) {
        if to <= self.end {
            return;
        }
        let need = ((to - self.end) as usize).min(HISTORY);
        let w = self.width;
        let pulled = &mut self.scratch[..need * w];
        self.cons.read(pulled);
        for (i, frame) in pulled.chunks_exact(w).enumerate() {
            let at = ((self.end + i as u64) as usize % HISTORY) * w;
            self.frames[at..at + w].copy_from_slice(frame);
        }
        self.end += need as u64;
        self.start = self.start.max(self.end.saturating_sub(HISTORY as u64));
    }

    fn sample(&self, frame: u64, channel: usize) -> f32 {
        if frame < self.start || frame >= self.end {
            return 0.0;
        }
        self.frames[(frame as usize % HISTORY) * self.width + channel]
    }
}

impl Render {
    fn new(cons: Consumer, slots: usize) -> Self {
        let ahead = |v: f32| AtomicU32::new(v.to_bits());
        Self {
            busy: AtomicBool::new(false),
            inner: UnsafeCell::new(History::new(cons, slots)),
            directions: (0..slots)
                .map(|_| AHEAD.map(ahead))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            rebase: AtomicBool::new(false),
        }
    }

    fn direction(&self, k: usize) -> [f32; 3] {
        self.directions[k]
            .each_ref()
            .map(|a| f32::from_bits(a.load(Ordering::Relaxed)))
    }

    /// The render block of `node`: fills `abl` (deinterleaved float, one
    /// buffer per channel of the node's format) with its channels of this
    /// cycle's frames. Real-time safe: no locks, no allocation.
    ///
    /// # Safety
    ///
    /// `abl` must be the engine's buffer list for `frames` frames.
    unsafe fn render(
        &self,
        node: Node,
        silence: NonNull<Bool>,
        ts: &AudioTimeStamp,
        frames: AVAudioFrameCount,
        abl: NonNull<AudioBufferList>,
    ) {
        // SAFETY: the engine passes a list of `mNumberBuffers` buffers.
        let buffers: &[AudioBuffer] = unsafe {
            let list = abl.as_ptr();
            std::slice::from_raw_parts((*list).mBuffers.as_ptr(), (*list).mNumberBuffers as usize)
        };
        let n = frames as usize;
        // SAFETY (each `channel` below): the engine's buffers, each holding
        // `frames` f32s of a standard format.
        if self
            .busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            buffers.iter().for_each(|b| unsafe { channel(b, n) }.fill(0.0));
            return;
        }
        // SAFETY: held through `busy` until the store below.
        let h = unsafe { &mut *self.inner.get() };
        if self.rebase.swap(false, Ordering::AcqRel) {
            h.origin = None;
        }
        // Frames past this many (no IO cycle is that long) play silence.
        let want = n.min(HISTORY / 2);
        let first = h.locate(node, ts, want);
        h.fill_to(first + want as u64);
        let base = match node {
            Node::Bed => 0,
            Node::Object(k) => BED_CHANNELS + OBJECT_CHANNELS * k,
        };
        let mut quiet = true;
        for (c, b) in buffers.iter().enumerate().take(match node {
            Node::Bed => BED_CHANNELS,
            Node::Object(_) => 1,
        }) {
            for (i, o) in unsafe { channel(b, n) }.iter_mut().enumerate() {
                *o = if i < want { h.sample(first + i as u64, base + c) } else { 0.0 };
                quiet &= *o == 0.0;
            }
        }
        if let Node::Object(k) = node {
            let last = first + want.max(1) as u64 - 1;
            if (h.start..h.end).contains(&last) {
                for (a, axis) in self.directions[k].iter().zip(1..4) {
                    a.store(h.sample(last, base + axis).to_bits(), Ordering::Relaxed);
                }
            }
            if quiet {
                // SAFETY: the engine's flag for this call.
                unsafe { *silence.as_ptr() = Bool::YES };
            }
        }
        self.busy.store(false, Ordering::Release);
    }
}

/// One buffer of a render call's list as `f32`s, at most `n`.
///
/// # Safety
///
/// `b` must be a buffer the engine handed to a render block, for that call.
unsafe fn channel<'a>(b: &AudioBuffer, n: usize) -> &'a mut [f32] {
    let len = (b.mDataByteSize as usize / 4).min(n);
    if b.mData.is_null() || len == 0 {
        return &mut [];
    }
    // SAFETY: the caller's.
    unsafe { std::slice::from_raw_parts_mut(b.mData.cast::<f32>(), len) }
}

/// The running graph. Dropping it stops the engine, so no render block
/// runs after.
struct Engine {
    engine: Retained<AVAudioEngine>,
    objects: Vec<Retained<AVAudioSourceNode>>,
    rate: u32,
    channels: u32,
    /// The render blocks, kept for as long as their nodes.
    _blocks: Vec<RenderBlock>,
}

type RenderBlock = RcBlock<
    dyn Fn(NonNull<Bool>, NonNull<AudioTimeStamp>, AVAudioFrameCount, NonNull<AudioBufferList>) -> i32,
>;

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: a live engine.
        unsafe { self.engine.stop() };
    }
}

impl Engine {
    fn running(&self) -> bool {
        // SAFETY: a live engine.
        unsafe { self.engine.isRunning() }
    }

    /// Builds and starts the graph in the module docs, its source nodes
    /// reading `render`.
    fn start(render: &Arc<Render>, slots: usize) -> Result<Self, OutputError> {
        // SAFETY: AVAudioEngine calls on objects made here, in the order
        // Apple documents (attach, connect, prepare, start).
        unsafe {
            let engine = AVAudioEngine::new();
            let output = engine.outputNode();
            let hw = output.outputFormatForBus(0);
            let (rate, channels) = (hw.sampleRate(), hw.channelCount());
            if rate.is_nan() || rate <= 0.0 || channels == 0 {
                return Err(OutputError::NoDevice);
            }
            let format = |channels: u32| {
                AVAudioFormat::initStandardFormatWithSampleRate_channels(AVAudioFormat::alloc(), rate, channels)
                    .ok_or_else(|| OutputError::Device(format!("no {channels}-channel format at {rate} Hz")))
            };
            let (mono, stereo) = (format(1)?, format(2)?);
            let mixer = engine.mainMixerNode();
            if channels > 2 {
                // The main mixer at the device's layout; the bed's stereo
                // lands on its front pair.
                let layout = hw.channelLayout().unwrap_or_else(|| {
                    AVAudioChannelLayout::layoutWithLayoutTag(kAudioChannelLayoutTag_DiscreteInOrder | channels)
                });
                let device = AVAudioFormat::initStandardFormatWithSampleRate_channelLayout(
                    AVAudioFormat::alloc(),
                    rate,
                    &layout,
                );
                engine.connect_to_format(&mixer, &output, Some(&device));
            }

            let env = AVAudioEnvironmentNode::new();
            engine.attachNode(&env);
            env.setListenerPosition(AVAudio3DPoint { x: 0.0, y: 0.0, z: 0.0 });
            env.setListenerVectorOrientation(AVAudio3DVectorOrientation {
                forward: AVAudio3DPoint { x: 0.0, y: 0.0, z: -1.0 },
                up: AVAudio3DPoint { x: 0.0, y: 1.0, z: 0.0 },
            });
            if env.respondsToSelector(sel!(setOutputType:)) {
                env.setOutputType(AVAudioEnvironmentOutputType::Auto);
            }
            if env.respondsToSelector(sel!(setListenerHeadTrackingEnabled:)) {
                env.setListenerHeadTrackingEnabled(true);
            }
            let distance = env.distanceAttenuationParameters();
            distance.setReferenceDistance(RADIUS);
            distance.setRolloffFactor(0.0);
            env.reverbParameters().setEnable(false);
            let algorithm = best_algorithm(&env);
            let env_format = match env_layout(channels) {
                Some(tag) => AVAudioFormat::initStandardFormatWithSampleRate_channelLayout(
                    AVAudioFormat::alloc(),
                    rate,
                    &AVAudioChannelLayout::layoutWithLayoutTag(tag),
                ),
                None => stereo.clone(),
            };
            engine.connect_to_format(&env, &mixer, Some(&env_format));

            let mut blocks = Vec::with_capacity(1 + slots);
            let bed = source_node(render, Node::Bed, &stereo, &mut blocks);
            engine.attachNode(&bed);
            engine.connect_to_format(&bed, &mixer, Some(&stereo));
            let mut objects = Vec::with_capacity(slots);
            for k in 0..slots {
                let node = source_node(render, Node::Object(k), &mono, &mut blocks);
                engine.attachNode(&node);
                engine.connect_to_format(&node, &env, Some(&mono));
                node.setRenderingAlgorithm(algorithm);
                if node.respondsToSelector(sel!(setSourceMode:)) {
                    node.setSourceMode(AVAudio3DMixingSourceMode::PointSource);
                }
                if node.respondsToSelector(sel!(setPointSourceInHeadMode:)) {
                    node.setPointSourceInHeadMode(AVAudio3DMixingPointSourceInHeadMode::Mono);
                }
                node.setReverbBlend(0.0);
                node.setPosition(point(AHEAD));
                objects.push(node);
            }
            // Kept by the graph from here; ours only until the engine runs.
            drop(bed);

            render.rebase.store(true, Ordering::Release);
            engine.prepare();
            engine
                .startAndReturnError()
                .map_err(|e| OutputError::Device(e.localizedDescription().to_string()))?;
            Ok(Self {
                engine,
                objects,
                rate: rate as u32,
                channels,
                _blocks: blocks,
            })
        }
    }
}

/// A source node of `format` whose render block plays `node`'s channels.
///
/// # Safety
///
/// `format` must be a standard (deinterleaved float) format.
unsafe fn source_node(
    render: &Arc<Render>,
    node: Node,
    format: &AVAudioFormat,
    blocks: &mut Vec<RenderBlock>,
) -> Retained<AVAudioSourceNode> {
    let r = Arc::clone(render);
    let block: RenderBlock = RcBlock::new(
        move |silence: NonNull<Bool>,
              ts: NonNull<AudioTimeStamp>,
              frames: AVAudioFrameCount,
              abl: NonNull<AudioBufferList>|
              -> i32 {
            // SAFETY: the engine's arguments for this render call.
            unsafe { r.render(node, silence, ts.as_ref(), frames, abl) };
            0
        },
    );
    // SAFETY: a standard format and a block of the render block's type.
    let made = unsafe {
        AVAudioSourceNode::initWithFormat_renderBlock(AVAudioSourceNode::alloc(), format, RcBlock::as_ptr(&block))
    };
    blocks.push(block);
    made
}

/// `.auto` where the system offers it (macOS 13 on), else HRTF HQ.
fn best_algorithm(env: &AVAudioEnvironmentNode) -> AVAudio3DMixingRenderingAlgorithm {
    let auto = AVAudio3DMixingRenderingAlgorithm::Auto;
    // SAFETY: a live node.
    let offered = unsafe { env.applicableRenderingAlgorithms() };
    let has = (0..offered.count()).any(|i| offered.objectAtIndex(i).integerValue() == auto.0);
    if has { auto } else { AVAudio3DMixingRenderingAlgorithm::HRTFHQ }
}

/// The environment node's output layout for a device of `channels`
/// channels: `None` for stereo (and 3 channels, which it cannot render),
/// else the largest of its speaker layouts that fits. It renders no LFE, so
/// 5.1 gets 5.0 and 7.1 gets 7.0.
fn env_layout(channels: u32) -> Option<AudioChannelLayoutTag> {
    match channels {
        0..=3 => None,
        4 => Some(kAudioChannelLayoutTag_AudioUnit_4),
        5 | 6 => Some(kAudioChannelLayoutTag_AudioUnit_5_0),
        7 => Some(kAudioChannelLayoutTag_AudioUnit_6_0),
        _ => Some(kAudioChannelLayoutTag_AudioUnit_7_0),
    }
}

fn point(direction: [f32; 3]) -> AVAudio3DPoint {
    let [x, y, z] = objects::engine_position(direction, RADIUS);
    AVAudio3DPoint { x, y, z }
}

/// The spatial output: an [`AudioSink`] whose frames carry
/// [`MAX_OBJECTS`] object slots after the stereo bed. Not `Send`: open it
/// on the thread that feeds it (as `DeviceSink`).
pub struct SpatialSink {
    prod: Producer,
    render: Arc<Render>,
    engine: Option<Engine>,
    slots: usize,
    rate: u32,
    channels: u32,
    /// The direction each slot's node was last moved to.
    placed: Vec<[f32; 3]>,
    retry_at: Option<Instant>,
    reopens: u32,
}

impl SpatialSink {
    /// Starts the engine on the default output device with
    /// [`MAX_OBJECTS`] slots. An error means the stereo path should play
    /// instead.
    pub fn open_default() -> Result<Self, OutputError> {
        Self::open(MAX_OBJECTS)
    }

    pub fn open(slots: usize) -> Result<Self, OutputError> {
        let slots = slots.clamp(1, MAX_OBJECTS);
        let (prod, cons) = ring_with(RING_FRAMES, objects::frame_width(slots));
        let render = Arc::new(Render::new(cons, slots));
        let engine = Engine::start(&render, slots)?;
        Ok(Self {
            prod,
            render,
            rate: engine.rate,
            channels: engine.channels,
            engine: Some(engine),
            slots,
            placed: vec![AHEAD; slots],
            retry_at: None,
            reopens: 0,
        })
    }

    /// The device's channel count (2 for headphones and the built-in
    /// speakers).
    pub fn output_channels(&self) -> u32 {
        self.channels
    }

    /// Times the engine was rebuilt after it stopped.
    pub fn reopen_count(&self) -> u32 {
        self.reopens
    }

    /// Moves each slot's node to the direction its last frame carried.
    fn place(&mut self) {
        let Some(engine) = &self.engine else {
            return;
        };
        for (k, node) in engine.objects.iter().enumerate() {
            let d = self.render.direction(k);
            let moved = d
                .iter()
                .zip(&self.placed[k])
                .any(|(a, b)| (a - b).abs() > 1e-4);
            if moved && d.iter().all(|v| v.is_finite()) {
                // SAFETY: a live node; AVAudioMixing properties may be set
                // while the engine runs.
                unsafe { node.setPosition(point(d)) };
                self.placed[k] = d;
            }
        }
    }

    fn rebuild(&mut self) {
        self.engine = None;
        match Engine::start(&self.render, self.slots) {
            Ok(engine) => {
                self.rate = engine.rate;
                self.channels = engine.channels;
                self.engine = Some(engine);
                self.placed = vec![AHEAD; self.slots];
                self.reopens += 1;
                self.retry_at = None;
            }
            Err(_) => self.retry_at = Some(Instant::now() + Duration::from_secs(1)),
        }
    }
}

impl AudioSink for SpatialSink {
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
    /// False while the engine is stopped (the device went, or changed
    /// format) and not yet rebuilt.
    fn connected(&self) -> bool {
        self.engine.as_ref().is_some_and(Engine::running)
    }
    fn maintain(&mut self) {
        if !self.connected() {
            if self.retry_at.is_none_or(|t| Instant::now() >= t) {
                self.rebuild();
            }
            return;
        }
        self.place();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(t: f64) -> AudioTimeStamp {
        AudioTimeStamp {
            mSampleTime: t,
            mFlags: AudioTimeStampFlags::SampleTimeValid,
            // SAFETY: a plain C struct; zero is a valid value of each field.
            ..unsafe { std::mem::zeroed() }
        }
    }

    /// Two slots' wide frames, frame `i` carrying `i` in every signal.
    fn frames(from: usize, n: usize) -> Vec<f32> {
        let w = objects::frame_width(2);
        let mut out = vec![0.0; n * w];
        for (i, f) in out.chunks_exact_mut(w).enumerate() {
            let v = (from + i) as f32;
            f[0] = v;
            f[1] = -v;
            f[2] = v;
            f[3..6].copy_from_slice(&[0.0, 0.0, 1.0]);
            f[6] = 2.0 * v;
            f[7..10].copy_from_slice(&[1.0, 0.0, 0.0]);
        }
        out
    }

    #[test]
    fn every_node_of_a_cycle_reads_the_same_frames_in_any_order() {
        let (mut p, c) = ring_with(64, objects::frame_width(2));
        assert_eq!(p.write(&frames(0, 40)), 40);
        let mut h = History::new(c, 2);
        // Cycle at sample time 1000: the slot pulls first, then the bed.
        let f = h.locate(Node::Object(1), &stamp(1000.0), 8);
        h.fill_to(f + 8);
        assert_eq!(f, 0);
        assert_eq!(h.locate(Node::Bed, &stamp(1000.0), 8), 0);
        assert_eq!(h.locate(Node::Object(0), &stamp(1000.0), 8), 0);
        assert_eq!((h.sample(3, 0), h.sample(3, 6)), (3.0, 6.0));
        // Next cycle: the bed first this time; one pull serves both.
        let f = h.locate(Node::Bed, &stamp(1008.0), 8);
        h.fill_to(f + 8);
        assert_eq!((f, h.end), (8, 16));
        assert_eq!(h.locate(Node::Object(1), &stamp(1008.0), 8), 8);
        assert_eq!(h.sample(15, 1), -15.0);
    }

    #[test]
    fn a_skipped_cycle_or_a_restarted_clock_consumes_nothing_for_it() {
        let (mut p, c) = ring_with(64, objects::frame_width(2));
        assert_eq!(p.write(&frames(0, 40)), 40);
        let mut h = History::new(c, 2);
        let f = h.locate(Node::Bed, &stamp(0.0), 8);
        h.fill_to(f + 8);
        // The engine skipped a cycle: play on from frame 8, not 16.
        let f = h.locate(Node::Bed, &stamp(16.0), 8);
        assert_eq!(f, 8);
        h.fill_to(f + 8);
        assert_eq!(h.sample(8, 0), 8.0);
        // A rebuilt engine starts its clock at 0 again.
        let f = h.locate(Node::Bed, &stamp(0.0), 8);
        assert_eq!(f, 16);
    }

    #[test]
    fn past_the_ring_is_silence_and_an_underrun() {
        let (mut p, c) = ring_with(64, objects::frame_width(2));
        assert_eq!(p.write(&frames(0, 4)), 4);
        let mut h = History::new(c, 2);
        let f = h.locate(Node::Bed, &stamp(0.0), 8);
        h.fill_to(f + 8);
        assert_eq!((h.sample(3, 0), h.sample(5, 0)), (3.0, 0.0));
        assert_eq!(p.stats().underruns, 1);
    }

    #[test]
    fn layouts_for_each_device_width() {
        assert_eq!(env_layout(2), None);
        assert_eq!(env_layout(3), None);
        assert_eq!(env_layout(4), Some(kAudioChannelLayoutTag_AudioUnit_4));
        assert_eq!(env_layout(6), Some(kAudioChannelLayoutTag_AudioUnit_5_0));
        assert_eq!(env_layout(8), Some(kAudioChannelLayoutTag_AudioUnit_7_0));
        assert_eq!(env_layout(12), Some(kAudioChannelLayoutTag_AudioUnit_7_0));
    }

    /// Plays a tone through a real engine when a device is there.
    #[test]
    #[ignore = "needs an output device"]
    fn the_engine_starts_on_this_machine() {
        let mut sink = SpatialSink::open_default().expect("engine");
        assert!(sink.connected());
        let w = objects::frame_width(MAX_OBJECTS);
        let mut block = vec![0.0; 480 * w];
        for (i, f) in block.chunks_exact_mut(w).enumerate() {
            f[2] = (i as f32 * 0.1).sin() * 0.2;
            f[3..6].copy_from_slice(&[1.0, 0.0, 0.0]);
        }
        for _ in 0..50 {
            let _ = sink.write(&block);
            sink.maintain();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(sink.stats().played_frames > 0);
    }
}
