//! The audio output of the native window: a thread of its own that owns the
//! sink, feeds it and says what is heard ("How it plays" in the module's
//! docs). The browser's is `app/browser/audition_output.rs`.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use audio::sink::{AudioSink, NullSink, SinkStats};

use super::stream;
use super::{Now, Playback, SoundError};

enum Cmd {
    Play { samples: Arc<[f32]>, from: usize, region: Option<(usize, usize)> },
    Stream(Box<dyn stream::Source>),
    Stop,
}

#[derive(Default)]
struct Shared {
    playing: AtomicBool,
    /// The frame being heard, at the sink's rate; a stream's own place.
    position: AtomicU64,
    /// Counts what was asked to play, so who asked knows whether it is
    /// still theirs.
    turn: AtomicU64,
}

/// A headless sink: a `NullSink` whose device time is the wall clock.
struct Paced {
    sink: NullSink,
    last: Instant,
    owed: f64,
}

impl Paced {
    fn new(rate: u32) -> Self {
        Self {
            sink: NullSink::new(rate, 1 << 15),
            last: Instant::now(),
            owed: 0.0,
        }
    }
}

impl AudioSink for Paced {
    fn sample_rate(&self) -> u32 {
        self.sink.sample_rate()
    }
    fn queued_frames(&self) -> usize {
        self.sink.queued_frames()
    }
    fn free_frames(&self) -> usize {
        self.sink.free_frames()
    }
    fn write(&mut self, samples: &[f32]) -> usize {
        self.sink.write(samples)
    }
    fn stats(&self) -> SinkStats {
        self.sink.stats()
    }
    fn maintain(&mut self) {
        let now = Instant::now();
        self.owed +=
            now.duration_since(self.last).as_secs_f64() * f64::from(self.sink.sample_rate());
        self.last = now;
        let queued = self.sink.queued_frames();
        let n = (self.owed as usize).min(queued);
        // A device with nothing left to play plays nothing: the time it was
        // silent for is not owed to the sound after.
        self.owed = if n == queued { 0.0 } else { self.owed - n as f64 };
        if n > 0 {
            self.sink.advance(n);
        }
    }
}

/// The audio thread and the way to it.
pub struct Output {
    tx: Option<mpsc::Sender<Cmd>>,
    shared: Arc<Shared>,
    rate: u32,
    name: &'static str,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Output {
    /// The system's default output device.
    pub fn device() -> Result<Self, SoundError> {
        Self::spawn("device", || {
            audio::output::DeviceSink::open_default()
                .map(|s| Box::new(s) as Box<dyn AudioSink>)
                .map_err(|e| format!("no audio output: {e}"))
        })
    }

    /// A headless sink at `rate` Hz that plays in real time to nowhere.
    pub fn paced_null(rate: u32) -> Result<Self, SoundError> {
        Self::spawn("headless", move || {
            Ok(Box::new(Paced::new(rate)) as Box<dyn AudioSink>)
        })
    }

    fn spawn(
        name: &'static str,
        open: impl FnOnce() -> Result<Box<dyn AudioSink>, String> + Send + 'static,
    ) -> Result<Self, SoundError> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        let join = std::thread::Builder::new()
            .name("audition".into())
            .spawn(move || match open() {
                Ok(sink) => {
                    let _ = ready_tx.send(Ok(sink.sample_rate()));
                    run(rx, thread_shared, sink);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| SoundError::Failed(format!("the audio thread did not start: {e}")))?;
        let rate = ready_rx
            .recv()
            .map_err(|_| SoundError::Failed("the audio thread stopped".into()))?
            .map_err(SoundError::Failed)?;
        Ok(Self {
            tx: Some(tx),
            shared,
            rate,
            name,
            join: Some(join),
        })
    }

    /// The sink's rate, Hz.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    /// Play `samples` (stereo at [`Self::rate`]) from frame `from`,
    /// replacing what plays.
    pub fn play(&self, samples: Arc<[f32]>, from: usize) {
        self.play_looped(samples, from, None);
    }

    /// [`Self::play`], repeating frames `region` until stopped.
    pub fn play_looped(&self, samples: Arc<[f32]>, from: usize, region: Option<(usize, usize)>) {
        self.begin(from as u64);
        self.send(Cmd::Play { samples, from, region });
    }

    fn begin(&self, from: u64) -> u64 {
        self.shared.position.store(from, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
        self.shared.turn.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Play what `source` makes, replacing what plays: its turn, for
    /// [`Self::heard`].
    pub fn stream(&self, source: Box<dyn stream::Source>) -> u64 {
        let turn = self.begin(source.at());
        self.send(Cmd::Stream(source));
        turn
    }

    /// The place of the stream of `turn` being heard; `None` once it has
    /// ended, or something else plays.
    pub fn heard(&self, turn: u64) -> Option<u64> {
        (self.playing() && self.shared.turn.load(Ordering::Relaxed) == turn).then(|| self.position())
    }

    pub fn stop(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        self.send(Cmd::Stop);
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// The frame being heard, at [`Self::rate`].
    pub fn position(&self) -> u64 {
        self.shared.position.load(Ordering::Relaxed)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop.
        self.tx = None;
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(rx: mpsc::Receiver<Cmd>, shared: Arc<Shared>, mut sink: Box<dyn AudioSink>) {
    let mut playback: Option<Now> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(Cmd::Play { samples, from, region }) => {
                playback = Some(Now::Clip(Playback::looped(samples, from, region)));
                shared.playing.store(true, Ordering::Relaxed);
            }
            Ok(Cmd::Stream(source)) => {
                playback = Some(Now::Stream(stream::Streaming::new(source, sink.sample_rate())));
                shared.playing.store(true, Ordering::Relaxed);
            }
            Ok(Cmd::Stop) => {
                playback = None;
                shared.playing.store(false, Ordering::Relaxed);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        sink.maintain();
        if let Some(p) = &mut playback {
            let (at, ended) = p.step(&mut *sink);
            shared.position.store(at, Ordering::Relaxed);
            if ended {
                playback = None;
                shared.playing.store(false, Ordering::Relaxed);
            }
        }
    }
}
