//! One reusable post-tick sample. Only report data changes hands. The live
//! tally keeps the clock, player bindings and last sample for event hooks.
//! No worker holds a runtime, a guest view, or a reference to the sim.
use super::{Detail, State, state_hash, telemetry};
use live_telemetry::havok_agents::digest;
use sim_bench::metrics::{CensusSample, Verification};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

/// Runs on the verification thread (inline in the reference arm). Keep
/// probe output in the ordered records so a tally reset retires it too.
/// Never lock State here: flush_verification may be waiting under its lock.
pub(super) type ArenaObserver = dyn FnMut(&mut Verification, u32, Option<&[u8]>) + Send;

#[derive(Default)]
pub(super) struct Sample {
    /// Install once on the reusable sample before the first handoff.
    pub(super) arena_observer: Option<Box<ArenaObserver>>,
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
    pub(super) fn for_match() -> Box<Self> {
        Box::new(Self {
            arena_observer: Some(Box::new(|records, tick, bytes| {
                super::observe_arena_probe(&mut records.arena_probe, tick, bytes);
            })),
            ..Default::default()
        })
    }

    /// The read half of lockstep::hash_sim_blocks, before the census.
    pub(super) fn capture_arena(&mut self, guest: &runtime::Guest, enabled: bool) -> bool {
        self.region = enabled
            .then(|| {
                let _arena = timeline::sim_loop::work("arena_hash");
                lockstep::capture_arena(guest, lockstep::SimRegion::HALO2, &mut self.arena)
            })
            .flatten();
        !enabled || self.region.is_some()
    }

    /// Read after the census and voice tick. Inline verification hashes
    /// directly during the walk, without copying the heap byte stream.
    pub(super) fn capture_heap(
        &mut self,
        guest: &runtime::Guest,
        components: bool,
        threaded: bool,
    ) {
        self.components = components;
        if components {
            let _heap = timeline::sim_loop::work("heap_digest");
            if threaded {
                self.heap.capture(guest);
            } else {
                self.havok = digest::read(guest).ok();
            }
        }
    }

    fn record(&mut self) {
        let snap = std::mem::take(&mut self.snapshot);
        let tick = snap.tick as u32;
        self.blocks.clear();
        let arena = self.region.map(|(_, ext)| {
            let _arena = timeline::sim_loop::work("arena_hash");
            lockstep::hash_captured_blocks(
                &self.arena,
                ext,
                sim_bench::diff::ARENA_BLOCK as usize,
                &mut self.blocks,
            )
        });
        let gameplay = {
            let _hash = timeline::sim_loop::work("gameplay_hash");
            state_hash::gameplay(&snap, self.rng)
        };
        self.records.hash(self.detail, tick, gameplay, arena);
        self.records.census(tick, &self.census);
        if self.components {
            let _components = timeline::sim_loop::work("components");
            let mut components = state_hash::components(&snap, self.rng);
            if let Some(events) = self.voices.take() {
                components.push(("sound.voices".into(), events));
            }
            let havok = self
                .havok
                .take()
                .or_else(|| {
                    let _heap = timeline::sim_loop::work("heap_digest");
                    self.heap.finish()
                })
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
            if let Some(observe) = &mut self.arena_observer {
                // A failed recapture of this same tick must replace the old
                // probe too. The allocation may still contain prior bytes.
                let bytes = self.region.map(|_| self.arena.as_slice());
                observe(&mut self.records, tick, bytes);
            }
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
            let _wait = timeline::sim_loop::work("verify_wait");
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
            let _handoff = timeline::sim_loop::work("verify_handoff");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_observer_borrows_the_ordered_capture_before_reuse() {
        for threaded in [false, true] {
            let worker = threaded.then(|| Worker::start().unwrap());
            let (send, seen) = mpsc::channel();
            let mut sample = Box::<Sample>::default();
            sample.detail = Detail::Full;
            sample.arena = vec![1, 2, 3];
            let address = sample.arena.as_ptr() as usize;
            sample.arena_observer = Some(Box::new(move |_, tick, bytes| {
                let capture = bytes.map(|b| (b.as_ptr() as usize, b.to_vec()));
                send.send((thread::current().id(), tick, capture)).unwrap();
            }));
            let verifier = match &worker {
                Some(w) => w.thread.as_ref().unwrap().thread().id(),
                None => thread::current().id(),
            };

            for (tick, readable, components) in [
                (7, true, true),
                (7, false, true),
                (8, true, true),
                (9, true, false),
            ] {
                sample.snapshot.tick = tick;
                sample.components = components;
                sample.region = readable.then_some((0x1000, None));
                if readable {
                    sample.arena[0] = tick as u8;
                }
                if let Some(w) = &worker {
                    w.send.as_ref().unwrap().send(sample).unwrap();
                    sample = w.done.recv().unwrap();
                } else {
                    sample.record();
                }
                // The callback must be finished before the box comes back.
                if components {
                    let capture = readable.then_some((address, vec![tick as u8, 2, 3]));
                    assert_eq!(seen.try_recv().unwrap(), (verifier, tick as u32, capture));
                }
                assert!(seen.try_recv().is_err());
            }
        }
    }
}
