//! One reusable post-tick sample. Only report data changes hands. The live
//! tally keeps the clock, player bindings and last sample for event hooks.
//! No worker holds a runtime, a guest view, or a reference to the sim.
use super::{Detail, State, state_hash, telemetry};
use live_telemetry::havok_agents::digest;
use sim_bench::metrics::{CensusSample, Verification};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

#[derive(Default)]
pub(super) struct Sample {
    arena: Vec<u8>,
    region: Option<(u32, Option<u64>)>,
    blocks: Vec<u64>,
    heap: digest::Capture,
    havok: Option<digest::Digest>,
    components: bool,
    snapshot: telemetry::Snapshot,
    rng: Option<u32>,
    voices: Option<String>,
    census: CensusSample,
    detail: Detail,
    records: Verification,
}

impl Sample {
    /// Capture all live inputs at their ordinary boundary. In the inline
    /// arm the walk hashes directly, without a second copy of heap bytes.
    pub(super) fn capture(
        &mut self,
        guest: &runtime::Guest,
        arena: bool,
        components: bool,
        threaded: bool,
    ) -> bool {
        self.region = arena
            .then(|| lockstep::capture_arena(guest, lockstep::SimRegion::HALO2, &mut self.arena))
            .flatten();
        self.components = components;
        if components {
            if threaded {
                self.heap.capture(guest);
            } else {
                self.havok = digest::read(guest).ok();
            }
        }
        !arena || self.region.is_some()
    }

    fn record(&mut self) {
        let snap = std::mem::take(&mut self.snapshot);
        let tick = snap.tick as u32;
        self.blocks.clear();
        let arena = self.region.map(|(_, ext)| {
            lockstep::hash_captured_blocks(
                &self.arena,
                ext,
                sim_bench::diff::ARENA_BLOCK as usize,
                &mut self.blocks,
            )
        });
        self.records.hash(
            self.detail,
            tick,
            state_hash::gameplay(&snap, self.rng),
            arena,
        );
        self.records.census(tick, &self.census);
        if self.components {
            let mut components = state_hash::components(&snap, self.rng);
            if let Some(events) = self.voices.take() {
                components.push(("sound.voices".into(), events));
            }
            let havok = self
                .havok
                .take()
                .or_else(|| self.heap.finish())
                .map_or_else(
                    || "unreadable".to_owned(),
                    |d| {
                        format!(
                            "hash={:016x} bodies={} constraints={} pairs={} heap={}",
                            d.hash, d.bodies, d.constraints, d.pairs, d.heap_used
                        )
                    },
                );
            components.push(("havok.world".into(), havok));
            self.records
                .components(tick, self.region.map(|r| r.0), components, &self.blocks);
        }
    }
}

pub(super) struct Worker {
    send: Option<SyncSender<Box<Sample>>>,
    done: Receiver<Box<Sample>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(super) fn start() -> std::io::Result<Self> {
        let (send, jobs) = mpsc::sync_channel::<Box<Sample>>(1);
        let (results, done) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("sim-verification".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    job.record();
                    if results.send(job).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send: Some(send),
            done,
            thread: Some(thread),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // There is only one box. Even on abort its return fits in done.
        self.send.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl State {
    /// This may wait under the sim lock. The worker never needs that lock.
    pub(super) fn flush_verification(&mut self) {
        if self.sample.is_none() {
            let worker = self.worker.as_ref().expect("missing verification worker");
            let mut done = worker.done.recv().expect("sim verification worker stopped");
            std::mem::swap(&mut done.records, self.tally.verification_mut());
            self.sample = Some(done);
        }
    }

    pub(super) fn verify(
        &mut self,
        snapshot: telemetry::Snapshot,
        rng: Option<u32>,
        census: CensusSample,
        voices: Option<String>,
    ) {
        let mut sample = self.sample.take().expect("previous sample still pending");
        sample.snapshot = snapshot;
        sample.rng = rng;
        sample.voices = voices;
        sample.census = census;
        sample.detail = self.tally.detail();
        std::mem::swap(&mut sample.records, self.tally.verification_mut());
        if let Some(worker) = &self.worker {
            worker
                .send
                .as_ref()
                .unwrap()
                .send(sample)
                .expect("sim verification worker stopped");
        } else {
            sample.record();
            std::mem::swap(&mut sample.records, self.tally.verification_mut());
            self.sample = Some(sample);
        }
    }
}
