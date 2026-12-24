//! Real-time sound presentation. Only owned requests and scene data cross
//! the thread boundary. The sound table and guest memory stay on the caller.

use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

use sim_sound::events::TableEvent;
use sim_sound::feed::{FeedVoice, PlaybackFx, Scene, TableHost};
use sim_sound::instances::{Handle, TagIndex};

enum Update {
    Event(TableEvent),
    Playback(Handle, Box<PlaybackFx>),
    Environment([u32; 12]),
}

enum Work {
    Frame(Option<String>, Vec<Update>, Scene),
    Prefetch(Option<String>, TagIndex, i8, i8),
    Clear(SyncSender<()>),
    Voices(SyncSender<Vec<FeedVoice>>),
    Counters(SyncSender<Vec<(&'static str, u64)>>),
    Stop,
}

pub(super) struct Playback {
    pending: Vec<Update>,
    queue: SyncSender<Work>,
    thread: Option<JoinHandle<()>>,
}

impl Playback {
    pub(super) fn spawn<H: TableHost + 'static>(
        mut host: H,
        select: impl Fn(&mut H, Option<String>) + Send + 'static,
    ) -> std::io::Result<Self> {
        // At most one waiting scene. Backpressure keeps starts, stops and
        // their frames together even when opening a map stalls the worker.
        let (queue, rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new().name("sound-playback".into()).spawn(move || {
            while let Ok(work) = rx.recv() {
                match work {
                    Work::Frame(map, changes, scene) => {
                        select(&mut host, map);
                        for change in changes {
                            match change {
                                Update::Event(e) => host.event(&e),
                                Update::Playback(h, fx) => host.playback(h, &fx),
                                Update::Environment(env) => host.environment(env),
                            }
                        }
                        host.frame(&scene);
                    }
                    Work::Prefetch(map, tag, range, perm) => {
                        select(&mut host, map);
                        host.prefetch(tag, range, perm);
                    }
                    Work::Clear(reply) => {
                        host.clear();
                        let _ = reply.send(());
                    }
                    Work::Voices(reply) => { let _ = reply.send(host.voices()); }
                    Work::Counters(reply) => { let _ = reply.send(host.counters()); }
                    Work::Stop => break,
                }
            }
        })?;
        Ok(Self { pending: Vec::new(), queue, thread: Some(thread) })
    }

    fn send(&self, work: Work) {
        self.queue.send(work).expect("sound playback worker stopped");
    }

    // Only explicit clears and diagnostics wait for earlier frames to finish.
    fn request<T>(&self, work: impl FnOnce(SyncSender<T>) -> Work) -> T {
        let (reply, result) = mpsc::sync_channel(1);
        self.send(work(reply));
        result.recv().expect("sound playback worker stopped during request")
    }
}

impl TableHost for Playback {
    fn event(&mut self, event: &TableEvent) {
        self.pending.push(Update::Event(*event));
    }

    fn playback(&mut self, handle: Handle, fx: &PlaybackFx) {
        self.pending.push(Update::Playback(handle, Box::new(*fx)));
    }

    fn environment(&mut self, reverb: [u32; 12]) {
        self.pending.push(Update::Environment(reverb));
    }

    fn prefetch(&mut self, tag: TagIndex, range: i8, perm: i8) {
        self.send(Work::Prefetch(crate::native_map::running_name(), tag, range, perm));
    }

    fn frame(&mut self, scene: &Scene) {
        self.submit(scene.clone());
    }

    fn submit(&mut self, scene: Scene) {
        let pending = std::mem::take(&mut self.pending);
        self.send(Work::Frame(crate::native_map::running_name(), pending, scene));
    }

    fn clear(&mut self) {
        self.pending.clear();
        self.request(Work::Clear);
    }

    fn voices(&self) -> Vec<FeedVoice> {
        self.request(Work::Voices)
    }

    fn counters(&self) -> Vec<(&'static str, u64)> {
        self.request(Work::Counters)
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.queue.send(Work::Stop);
        if let Some(thread) = self.thread.take() {
            if let Err(panic) = thread.join() {
                if !thread::panicking() {
                    std::panic::resume_unwind(panic);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
