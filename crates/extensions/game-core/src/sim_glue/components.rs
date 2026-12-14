//! One full-detail observation in flight. Only the simulation thread reads
//! guest memory. The worker owns both the observation and its delta recorder.
use super::{State, state_hash, telemetry};
use live_telemetry::havok_agents::digest;
use sim_bench::diff::Recorder;
use std::sync::mpsc::{self, Receiver, Sender};

pub(super) enum Heap {
    Ready(Option<digest::Digest>),
    Pending(digest::Captured),
}

pub(super) struct Sample {
    pub tick: u32,
    pub snap: telemetry::Snapshot,
    pub rng: Option<u32>,
    pub voices: Option<String>,
    pub heap: Heap,
    pub arena_base: Option<u32>,
    pub blocks: Vec<u64>,
}

impl Sample {
    fn record(self, recorder: &mut Recorder) -> Vec<u8> {
        let mut components = state_hash::components(&self.snap, self.rng);
        if let Some(events) = self.voices {
            components.push(("sound.voices".into(), events));
        }
        let (heap, buffer) = match self.heap {
            Heap::Ready(digest) => (digest, Vec::new()),
            Heap::Pending(captured) => captured.finish(),
        };
        let value = heap.map_or_else(
            || "unreadable".to_owned(),
            |d| {
                format!(
                    "hash={:016x} bodies={} constraints={} pairs={} heap={}",
                    d.hash, d.bodies, d.constraints, d.pairs, d.heap_used
                )
            },
        );
        components.push(("havok.world".into(), value));
        recorder.record_split(self.tick, self.arena_base, components, &self.blocks);
        buffer
    }
}

pub(super) struct Worker {
    send: Sender<(Sample, Recorder)>,
    done: Receiver<(Vec<u8>, Recorder)>,
    buffer: Vec<u8>,
    pending: bool,
}

impl Worker {
    pub fn start() -> std::io::Result<Self> {
        let (send, jobs) = mpsc::channel::<(Sample, Recorder)>();
        let (finish, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("sim-components".into())
            .spawn(move || {
                for (sample, mut recorder) in jobs {
                    let bytes = sample.record(&mut recorder);
                    if finish.send((bytes, recorder)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            done,
            buffer: Vec::new(),
            pending: false,
        })
    }
}

impl State {
    // Called under the tally lock. The worker never takes it, even on shutdown.
    pub(super) fn flush_components(&mut self) {
        if let Some(w) = &mut self.worker
            && w.pending
        {
            let _time = timeline::sim_loop::work("components");
            let (buffer, recorder) = w.done.recv().expect("sim component worker stopped");
            *self.tally.component_recorder() = recorder;
            w.buffer = buffer;
            w.pending = false;
        }
    }

    pub(super) fn heap_buffer(&mut self) -> Option<Vec<u8>> {
        self.flush_components();
        self.worker.as_mut().map(|w| std::mem::take(&mut w.buffer))
    }

    pub(super) fn record_components(&mut self, sample: Sample) {
        let _time = timeline::sim_loop::work("components");
        let recorder = self.tally.component_recorder();
        if let Some(w) = &mut self.worker {
            assert!(!w.pending);
            w.send
                .send((sample, std::mem::take(recorder)))
                .expect("sim component worker stopped");
            w.pending = true;
        } else {
            sample.record(recorder);
        }
    }
}
