//! Background work in the game process (docs/runtime/background/background-work.md).
//!
//! Work nobody is waiting on this frame (bot nav meshes and visibility
//! grids, hashing a map for a film, indexing sounds, uploads) runs on
//! threads below the game's own: utility QoS on Apple systems, nice
//! [`NICE`] on Linux. The scheduler then gives the guest, render, audio
//! and input threads the cores first, and a map load never waits behind a
//! background build for CPU.
//!
//! Every thread a background job starts lowers itself ([`spawn`],
//! [`spawn_scoped`], or [`lower_current`] first thing): a QoS class set on
//! one thread does not reliably carry to the threads it spawns.
//!
//! A job that splits across threads takes [`workers`] of them: a quarter
//! of the cores, at least one, or [`ENV`].
//!
//! The browser (wasm32) has one thread. There [`spawn`] queues the job
//! and the web runtime runs the queue between frames ([`run_queued`]); a
//! [`Job::join`] on a job not yet run runs it then.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::thread::JoinHandle;
use std::thread::{Builder, Scope, ScopedJoinHandle};

/// `H2_BACKGROUND_THREADS`: how many threads one background job may split
/// across (a positive number). Unset, `0` or not a number: a quarter of
/// the cores, at least one ([`workers_from`]).
pub const ENV: &str = "H2_BACKGROUND_THREADS";

/// The nice value a background thread takes on Linux.
pub const NICE: i32 = 10;

/// The worker cap for a background job: [`ENV`]'s value when it is a
/// positive number (at most `cpus`, at least one), else a quarter of
/// `cpus`, at least one.
pub fn workers_from(value: Option<&str>, cpus: usize) -> usize {
    let cpus = cpus.max(1);
    match value.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) if n > 0 => n.min(cpus),
        _ => (cpus / 4).max(1),
    }
}

/// This process is itself a load ([`load_process`]).
static LOAD_PROCESS: AtomicBool = AtomicBool::new(false);

/// Says that this process has no game in it, and that somebody waits for
/// all it does: Studio's level renderer calls it first thing. A background
/// thread that starts after it takes [`load_current`]'s priority, and a job
/// splits across [`load_workers`]: there is nothing here to give way to.
pub fn load_process() {
    LOAD_PROCESS.store(true, Ordering::Relaxed);
}

/// How many threads a job splits across in a process that called
/// [`load_process`], on `cpus` cores: two stay free for what it draws with
/// and the rest of the machine, and more than eight only wait for memory.
pub fn load_workers(cpus: usize) -> usize {
    cpus.saturating_sub(2).clamp(1, 8)
}

/// The worker cap for a background job on this machine ([`workers_from`]
/// over [`ENV`] and the available cores, or [`load_workers`] in a process
/// that is a load itself and has no [`ENV`]).
pub fn workers() -> usize {
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    let set = std::env::var(ENV).ok();
    if set.is_none() && LOAD_PROCESS.load(Ordering::Relaxed) {
        return load_workers(cpus);
    }
    workers_from(set.as_deref(), cpus)
}

/// A background job [`spawn`] started: a thread natively, a queued job in
/// the browser.
pub struct Job<T> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    thread: JoinHandle<T>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    page: page::Job<T>,
}

impl<T: Send> Job<T> {
    /// Waits for the job and gives its result; `Err` when it panicked.
    pub fn join(self) -> std::thread::Result<T> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        return self.thread.join();
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        return self.page.join();
    }

    /// Whether the job has finished.
    pub fn is_finished(&self) -> bool {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        return self.thread.is_finished();
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        return self.page.is_finished();
    }
}

/// Spawns `f` on a thread named `name` that lowers itself
/// ([`lower_current`]) before it runs `f`. In the browser: queues `f` for
/// [`run_queued`].
pub fn spawn<F, T>(name: impl Into<String>, f: F) -> io::Result<Job<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    spawn_named(name.into(), lower_current, f)
}

/// One-shot work the map loader must join before the first frame. Use
/// user-initiated QoS on Apple and normal thread priority elsewhere.
/// The browser uses the same cooperative queue for both kinds of job.
pub fn spawn_load<F, T>(name: impl Into<String>, f: F) -> io::Result<Job<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    spawn_named(name.into(), || {
        #[cfg(target_vendor = "apple")]
        imp::load();
    }, f)
}

fn spawn_named<T: Send + 'static>(name: String, setup: fn(), f: impl FnOnce() -> T + Send + 'static) -> io::Result<Job<T>> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return Builder::new().name(name).spawn(move || {
        setup();
        f()
    }).map(|thread| Job { thread });
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        let _ = setup;
        Ok(Job { page: page::spawn(name, f) })
    }
}

/// A browser job or service turn that takes at least this long is
/// reported to [`on_slow`]'s observer.
pub const SLOW: std::time::Duration = std::time::Duration::from_millis(4);

/// In the browser, `observe` sees each queued job, service turn and
/// [`every`] call that took at least [`SLOW`], with its name and how long
/// it took, after it returns: the web runtime logs them. Quick ones are not
/// reported, so a step's few dozen turns cost no log line each. Natively it
/// is not called.
pub fn on_slow(observe: fn(&str, std::time::Duration)) {
    page::on_slow(observe);
}

/// In the browser, the name of the job or service running now (the
/// innermost, when one runs another), or `None` between them: the web
/// runtime's panic hook prints it, so a job that panics names itself.
/// Natively always `None`.
pub fn running() -> Option<std::sync::Arc<str>> {
    page::running()
}

/// Runs the jobs [`spawn`] queued in the browser, and any they queue, in
/// order, then gives each [`serve`] service what has reached it; the web
/// runtime calls it at the start of each step. Natively the threads run
/// themselves and this does nothing.
pub fn run_queued() {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    page::run_queued();
}

/// Waits for `receiver`'s next message from a [`serve`] service, where a
/// thread would block in `recv`. In the browser no other thread can send
/// it, so this gives the page's services their messages until one has:
/// `Err` when none had any and nothing came, where a thread would wait for
/// good. It runs no queued job: its caller may hold a lock a job takes.
pub fn recv<T>(receiver: &std::sync::mpsc::Receiver<T>) -> Result<T, std::sync::mpsc::RecvError> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return receiver.recv();
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    page::recv(receiver)
}

/// What a [`serve`] handler asks for after a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Wait for more.
    Continue,
    /// The service is done: its receiver is dropped.
    Stop,
}

/// A service on `receiver`: `handle` takes each batch of messages (the
/// first that arrives and every other already waiting) until it answers
/// [`Flow::Stop`] or every sender is gone. Natively a [`spawn`]ed thread
/// that sleeps in `recv`. In the browser no thread can wait, so
/// [`run_queued`] hands it whatever has arrived since the last frame; a
/// sender there must not block on the service (`try_send`, an unbounded
/// channel, `try_recv` for a reply).
pub fn serve<T, F>(name: impl Into<String>, receiver: std::sync::mpsc::Receiver<T>, handle: F) -> io::Result<()>
where
    T: Send + 'static,
    F: FnMut(Vec<T>) -> Flow + Send + 'static,
{
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let mut handle = handle;
        spawn(name, move || {
            while let Ok(first) = receiver.recv() {
                let mut batch = vec![first];
                batch.extend(receiver.try_iter());
                if handle(batch) == Flow::Stop {
                    break;
                }
            }
        })
        .map(drop)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        page::serve(name.into(), receiver, handle);
        Ok(())
    }
}

/// Calls `f` now and then every `period` until it answers [`Flow::Stop`]:
/// work that polls (a retry, a refresh, a watcher). Natively a [`spawn`]ed
/// thread that sleeps `period` between calls. In the browser no thread can
/// sleep, so [`run_queued`] calls `f` at the start of the first step and
/// then at the first step at least `period` after its last call, by the
/// host's clock (`timeline::host_clock`). `f` must not wait for anything
/// the page runs: take what is there and come back next time.
pub fn every<F>(name: impl Into<String>, period: std::time::Duration, f: F) -> io::Result<()>
where
    F: FnMut() -> Flow + Send + 'static,
{
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let mut f = f;
        spawn(name, move || {
            while f() == Flow::Continue {
                std::thread::sleep(period);
            }
        })
        .map(drop)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        page::every(name.into(), period, f);
        Ok(())
    }
}

/// The browser's background: one thread, so a job waits in a queue until
/// the page runs it between frames, or until its [`Job::join`]. Built on
/// every target so its tests run natively.
#[cfg_attr(not(all(target_arch = "wasm32", target_os = "unknown")), allow(dead_code))]
mod page {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::time::Duration;
    use timeline::host_clock::Instant;

    type Work<T> = Box<dyn FnOnce() -> T + Send>;

    struct Slot<T> {
        name: Arc<str>,
        work: Option<Work<T>>,
        out: Option<T>,
    }

    static OBSERVE: Mutex<Option<fn(&str, Duration)>> = Mutex::new(None);
    static RUNNING: Mutex<Option<Arc<str>>> = Mutex::new(None);

    pub fn on_slow(observe: fn(&str, Duration)) {
        *lock(&OBSERVE) = Some(observe);
    }

    pub fn running() -> Option<Arc<str>> {
        lock(&RUNNING).clone()
    }

    /// Runs `f` as `name`: [`running`] names it meanwhile (and, after a
    /// panic in it, still does), and one that takes [`super::SLOW`] or
    /// longer is reported.
    fn timed<R>(name: &Arc<str>, f: impl FnOnce() -> R) -> R {
        let outer = lock(&RUNNING).replace(Arc::clone(name));
        let started = Instant::now();
        let out = f();
        let took = started.elapsed();
        *lock(&RUNNING) = outer;
        if took >= super::SLOW {
            let observe = *lock(&OBSERVE);
            if let Some(observe) = observe {
                observe(name, took);
            }
        }
        out
    }

    trait Queued: Send + Sync {
        fn run(&self);
    }

    impl<T: Send> Queued for Mutex<Slot<T>> {
        fn run(&self) {
            // Not held while the work runs: it may queue or join others.
            let (name, work) = {
                let mut slot = lock(self);
                (Arc::clone(&slot.name), slot.work.take())
            };
            let Some(work) = work else { return };
            let out = timed(&name, work);
            lock(self).out = Some(out);
        }
    }

    fn lock<S>(m: &Mutex<S>) -> MutexGuard<'_, S> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    static QUEUE: Mutex<VecDeque<Arc<dyn Queued>>> = Mutex::new(VecDeque::new());

    pub struct Job<T> {
        slot: Arc<Mutex<Slot<T>>>,
    }

    pub fn spawn<T: Send + 'static>(name: String, f: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        let slot = Arc::new(Mutex::new(Slot { name: name.into(), work: Some(Box::new(f) as Work<T>), out: None }));
        lock(&QUEUE).push_back(slot.clone());
        Job { slot }
    }

    /// [`super::recv`] in the browser.
    pub fn recv<T>(receiver: &std::sync::mpsc::Receiver<T>) -> Result<T, std::sync::mpsc::RecvError> {
        loop {
            match receiver.try_recv() {
                Ok(message) => return Ok(message),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(std::sync::mpsc::RecvError),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if !run_services() {
                        return receiver.try_recv().map_err(|_| std::sync::mpsc::RecvError);
                    }
                }
            }
        }
    }

    pub fn run_queued() {
        loop {
            // Its own statement: the queue is not locked while the job
            // runs, and a job may queue another.
            let next = lock(&QUEUE).pop_front();
            let Some(next) = next else { break };
            next.run();
        }
        run_services();
        // A service's handler may have queued jobs.
        if !lock(&QUEUE).is_empty() {
            run_queued();
        }
    }

    /// Gives each service what has reached it: whether any had messages.
    /// Each is taken out of its place only while it runs, so a handler that
    /// waits on another service ([`recv`] inside a handler, as a map load
    /// waits on the retire worker) runs that one; only a service already
    /// running further up the stack is skipped.
    ///
    /// The list is walked by index, not copied: while any pass runs,
    /// places are only appended (a handler may start a service, which gets
    /// its first turn at the next pass), and the services that ended are
    /// dropped once the outermost pass is done, so a nested pass never
    /// moves an outer one's index.
    fn run_services() -> bool {
        let mut ran = false;
        let count = lock(&SERVICES).len();
        *lock(&DEPTH) += 1;
        for i in 0..count {
            let place = Arc::clone(&lock(&SERVICES)[i]);
            let taken = std::mem::replace(&mut *lock(&place), Turn::Running);
            let Turn::Waiting(mut service) = taken else {
                // Running further up the stack, or ended: left as it was.
                *lock(&place) = taken;
                continue;
            };
            let (live, handled) = service();
            ran |= handled;
            *lock(&place) = if live { Turn::Waiting(service) } else { Turn::Ended };
        }
        let mut depth = lock(&DEPTH);
        *depth -= 1;
        if *depth == 0 {
            lock(&SERVICES).retain(|p| !matches!(*lock(p), Turn::Ended));
        }
        ran
    }

    /// A service's turn: whether it lives on, and whether it had messages.
    type Service = Box<dyn FnMut() -> (bool, bool) + Send>;

    /// Where a service is between turns.
    enum Turn {
        Waiting(Service),
        /// Its turn is on the stack.
        Running,
        /// It stopped; the outermost pass drops it.
        Ended,
    }

    type Place = Arc<Mutex<Turn>>;

    static SERVICES: Mutex<Vec<Place>> = Mutex::new(Vec::new());
    /// How many [`run_services`] passes are on the stack.
    static DEPTH: Mutex<u32> = Mutex::new(0);

    fn add_service(service: Service) {
        lock(&SERVICES).push(Arc::new(Mutex::new(Turn::Waiting(service))));
    }

    pub fn serve<T: Send + 'static>(
        name: String,
        receiver: std::sync::mpsc::Receiver<T>,
        mut handle: impl FnMut(Vec<T>) -> super::Flow + Send + 'static,
    ) {
        let name: Arc<str> = name.into();
        let service = move || {
            let mut batch = Vec::new();
            let gone = loop {
                match receiver.try_recv() {
                    Ok(message) => batch.push(message),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break false,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break true,
                }
            };
            let handled = !batch.is_empty();
            if handled && timed(&name, || handle(batch)) == super::Flow::Stop {
                return (false, true);
            }
            (!gone, handled)
        };
        add_service(Box::new(service));
    }

    /// [`super::every`] in the browser: a service whose turn calls `f`
    /// when `period` has passed since its last call (at once the first
    /// time). A call is not a message handled: a [`recv`] keeps no `every`
    /// service turning, and takes what `f` sent with its last `try_recv`.
    pub fn every(name: String, period: Duration, mut f: impl FnMut() -> super::Flow + Send + 'static) {
        let name: Arc<str> = name.into();
        let mut due: Option<Instant> = None;
        let service = move || {
            let now = Instant::now();
            if due.is_some_and(|d| now < d) {
                return (true, false);
            }
            if timed(&name, &mut f) == super::Flow::Stop {
                return (false, false);
            }
            due = Some(Instant::now() + period);
            (true, false)
        };
        add_service(Box::new(service));
    }

    impl<T: Send> Job<T> {
        pub fn join(self) -> std::thread::Result<T> {
            self.slot.run();
            lock(&self.slot)
                .out
                .take()
                .ok_or_else(|| Box::new("background job joined from inside itself") as Box<dyn std::any::Any + Send>)
        }

        pub fn is_finished(&self) -> bool {
            lock(&self.slot).out.is_some()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicU32, Ordering};

        /// The queue and the services are the process's: one test at a time.
        static SERIAL: Mutex<()> = Mutex::new(());

        /// Jobs wait for the queue, run in order (with the jobs they
        /// queue), and a join runs one that has not run yet.
        #[test]
        fn the_page_queue_runs_jobs_between_frames_or_at_a_join() {
            let _serial = lock(&SERIAL);
            static RAN: AtomicU32 = AtomicU32::new(0);
            let first = spawn("first".into(), || RAN.fetch_add(1, Ordering::SeqCst));
            let second = spawn("second".into(), || {
                spawn("inner".into(), || RAN.fetch_add(10, Ordering::SeqCst));
                RAN.fetch_add(100, Ordering::SeqCst)
            });
            assert!(!first.is_finished());
            assert_eq!(RAN.load(Ordering::SeqCst), 0, "nothing runs at spawn");
            run_queued();
            assert!(first.is_finished() && second.is_finished());
            assert_eq!(RAN.load(Ordering::SeqCst), 111, "and the job a job queued ran too");
            assert_eq!(first.join().unwrap(), 0);
            assert_eq!(second.join().unwrap(), 1);

            let early = spawn("early".into(), || 7);
            assert_eq!(early.join().unwrap(), 7, "a join runs a queued job");
            run_queued();
        }

        /// Only a job or service turn that took `SLOW` or longer is
        /// reported, after it returns; `running` names the innermost one
        /// while it runs.
        #[test]
        fn only_slow_jobs_are_reported_and_the_running_one_is_named() {
            let _serial = lock(&SERIAL);
            static SLOW_SEEN: Mutex<Vec<(String, Duration)>> = Mutex::new(Vec::new());
            static INSIDE: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
            fn inside() {
                lock(&INSIDE).push(running().map(|n| n.to_string()));
            }
            on_slow(|name, took| lock(&SLOW_SEEN).push((name.to_owned(), took)));
            spawn("quick".into(), inside);
            spawn("slow".into(), || {
                inside();
                spawn("nested".into(), inside).join().unwrap();
                inside();
                std::thread::sleep(crate::SLOW + Duration::from_millis(2));
            });
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            serve("slow service".into(), rx, |_| {
                std::thread::sleep(crate::SLOW);
                crate::Flow::Stop
            });
            tx.send(()).unwrap();
            run_queued();
            assert_eq!(running(), None, "nothing runs between jobs");
            let names: Vec<_> = lock(&INSIDE).drain(..).map(Option::unwrap).collect();
            assert_eq!(names, ["quick", "slow", "nested", "slow"]);
            let seen = std::mem::take(&mut *lock(&SLOW_SEEN));
            let names: Vec<_> = seen.iter().map(|(n, _)| n.as_str()).collect();
            assert_eq!(names, ["slow", "slow service"], "{seen:?}");
            assert!(seen.iter().all(|(_, took)| *took >= crate::SLOW));
            *lock(&OBSERVE) = None;
            assert!(lock(&SERVICES).is_empty());
        }

        /// A service takes what reached it since the last frame as one
        /// batch, never waits, and ends when it stops or its senders go.
        #[test]
        fn a_page_service_takes_each_frames_messages_and_ends() {
            let _serial = lock(&SERIAL);
            use std::sync::mpsc;
            static SEEN: Mutex<Vec<Vec<u32>>> = Mutex::new(Vec::new());
            let (tx, rx) = mpsc::channel::<u32>();
            serve("numbers".into(), rx, |batch| {
                let stop = batch.contains(&99);
                lock(&SEEN).push(batch);
                if stop { crate::Flow::Stop } else { crate::Flow::Continue }
            });
            run_queued();
            assert!(lock(&SEEN).is_empty(), "nothing arrived, nothing ran, nothing waited");
            tx.send(1).unwrap();
            tx.send(2).unwrap();
            run_queued();
            tx.send(3).unwrap();
            run_queued();
            assert_eq!(*lock(&SEEN), vec![vec![1, 2], vec![3]]);
            tx.send(99).unwrap();
            run_queued();
            assert!(lock(&SERVICES).is_empty(), "a stopped service is dropped");

            let (tx, rx) = mpsc::channel::<u32>();
            serve("gone".into(), rx, |_| crate::Flow::Continue);
            drop(tx);
            run_queued();
            assert!(lock(&SERVICES).is_empty(), "a service with no senders is dropped");
        }

        /// An `every` job runs at the first step, then only once its period
        /// has passed, until it stops; a `recv` does not keep it turning.
        #[test]
        fn a_page_every_job_runs_when_due_until_it_stops() {
            let _serial = lock(&SERIAL);
            static RAN: AtomicU32 = AtomicU32::new(0);
            every("slow".into(), std::time::Duration::from_secs(3600), || {
                RAN.fetch_add(1, Ordering::SeqCst);
                crate::Flow::Continue
            });
            run_queued();
            run_queued();
            assert_eq!(RAN.load(Ordering::SeqCst), 1, "once, then not before its period");
            let (_kept, never) = std::sync::mpsc::channel::<u32>();
            assert!(recv(&never).is_err(), "a recv does not spin on it");
            lock(&SERVICES).clear();

            static FAST: AtomicU32 = AtomicU32::new(0);
            every("fast".into(), std::time::Duration::ZERO, || {
                let n = FAST.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 3 { crate::Flow::Stop } else { crate::Flow::Continue }
            });
            for _ in 0..5 {
                run_queued();
            }
            assert_eq!(FAST.load(Ordering::SeqCst), 3, "a step each until it stopped");
            assert!(lock(&SERVICES).is_empty(), "a stopped job is dropped");
        }

        /// A page `recv` runs the services until its reply comes, and errs,
        /// rather than spins, when nothing left can send it. It runs no
        /// queued job: the caller may hold a lock the job takes.
        #[test]
        fn a_page_recv_runs_the_services_until_its_reply_comes() {
            let _serial = lock(&SERIAL);
            use std::sync::mpsc;
            let (to_service, requests) = mpsc::channel::<mpsc::Sender<u32>>();
            serve("echo".into(), requests, |batch| {
                for reply in batch {
                    let _ = reply.send(5);
                }
                crate::Flow::Continue
            });
            let job = spawn("queued".into(), || 1);
            let (reply, replies) = mpsc::channel();
            to_service.send(reply).unwrap();
            assert_eq!(recv(&replies), Ok(5));
            assert!(!job.is_finished(), "a recv runs services, not jobs");
            run_queued();
            assert!(job.is_finished());

            // A handler that waits on another service runs it: a load
            // waiting on the retire worker's fence from inside its own turn.
            let (to_fence, fences) = mpsc::channel::<mpsc::Sender<()>>();
            serve("fence".into(), fences, |batch| {
                for done in batch {
                    let _ = done.send(());
                }
                crate::Flow::Continue
            });
            let (to_load, loads) = mpsc::channel::<()>();
            static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            serve("load".into(), loads, move |_| {
                let (done, wait) = mpsc::channel();
                to_fence.send(done).unwrap();
                LOADED.store(recv(&wait).is_ok(), Ordering::SeqCst);
                crate::Flow::Continue
            });
            to_load.send(()).unwrap();
            run_queued();
            assert!(LOADED.load(Ordering::SeqCst), "the nested wait ran the fence's service");
            drop(to_load);
            run_queued();

            let (_kept, never) = mpsc::channel::<u32>();
            assert!(recv(&never).is_err(), "nothing can send it");
            drop(to_service);
            run_queued();
            assert!(lock(&SERVICES).is_empty());
        }
    }
}

/// [`spawn`] inside a [`std::thread::scope`].
pub fn spawn_scoped<'scope, 'env, F, T>(
    scope: &'scope Scope<'scope, 'env>,
    name: impl Into<String>,
    f: F,
) -> io::Result<ScopedJoinHandle<'scope, T>>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    Builder::new().name(name.into()).spawn_scoped(scope, move || {
        lower_current();
        f()
    })
}

/// Lowers the calling thread to background priority: `QOS_CLASS_UTILITY`
/// on Apple systems (as macOS's own indexing runs), nice [`NICE`] on Linux
/// (a nice value there is the thread's own). Elsewhere it does nothing.
/// Failure is ignored: the thread then runs at the default. In a process
/// that is a load itself ([`load_process`]) it is [`load_current`].
pub fn lower_current() {
    if LOAD_PROCESS.load(Ordering::Relaxed) {
        load_current();
    } else {
        imp::lower();
    }
}

/// Raises the calling thread to the top of the game's own: the guest
/// (simulation) thread and the render thread call it first thing.
/// `QOS_CLASS_USER_INTERACTIVE` on Apple systems, so a loaded machine keeps
/// them on a performance core instead of descheduling a tick for 70-200 ms;
/// elsewhere it does nothing. Failure is ignored.
pub fn raise_current() {
    imp::raise();
}

/// Sets the calling thread to the priority of a load the player waits for,
/// as [`spawn_load`]'s threads run: `QOS_CLASS_USER_INITIATED` on Apple
/// systems; elsewhere it does nothing. Failure is ignored.
pub fn load_current() {
    #[cfg(target_vendor = "apple")]
    imp::load();
}

/// A thread another thread may raise ([`raise_to_load`]): taken by the
/// thread itself ([`current_thread`]).
#[derive(Clone, Copy, Debug)]
pub struct ThreadRef(imp::Thread);

/// The calling thread, for [`raise_to_load`].
pub fn current_thread() -> ThreadRef {
    ThreadRef(imp::current())
}

/// Raises `thread` to [`load_current`]'s priority until the guard drops: a
/// background worker whose job in hand the player now waits for. Apple
/// systems only (`pthread_override_qos_class_start_np`); elsewhere nothing.
/// The guard must drop before the thread exits: its owner drops it when
/// the job ends.
pub fn raise_to_load(thread: ThreadRef) -> Raised {
    Raised(imp::raise_to_load(thread.0))
}

/// A raise from [`raise_to_load`]; dropping it ends the raise.
#[derive(Debug)]
pub struct Raised(imp::Override);

impl Drop for Raised {
    fn drop(&mut self) {
        imp::end_raise(&mut self.0);
    }
}

#[cfg(target_vendor = "apple")]
mod imp {
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        fn pthread_self() -> usize;
        fn pthread_override_qos_class_start_np(thread: usize, qos_class: u32, relative_priority: i32) -> usize;
        fn pthread_override_qos_class_end_np(over: usize) -> i32;
    }

    /// A `pthread_t`.
    pub type Thread = usize;
    /// A `pthread_override_t`, 0 when none (the start failed or it ended).
    pub type Override = usize;

    pub fn current() -> Thread {
        // SAFETY: no arguments; the calling thread's own handle.
        unsafe { pthread_self() }
    }

    pub fn raise_to_load(thread: Thread) -> Override {
        // SAFETY: `thread` is a live thread's handle (its owner ends the
        // raise before the thread exits); no pointers are read here.
        unsafe { pthread_override_qos_class_start_np(thread, QOS_CLASS_USER_INITIATED, 0) }
    }

    pub fn end_raise(over: &mut Override) {
        if *over != 0 {
            // SAFETY: `over` came from `pthread_override_qos_class_start_np`
            // and is ended once (then zeroed).
            unsafe { pthread_override_qos_class_end_np(*over) };
            *over = 0;
        }
    }
    /// `QOS_CLASS_UTILITY` from `sys/qos.h`.
    const QOS_CLASS_UTILITY: u32 = 0x11;

    /// `QOS_CLASS_USER_INITIATED` from `sys/qos.h`.
    const QOS_CLASS_USER_INITIATED: u32 = 0x19;

    pub fn load() {
        // SAFETY: sets the calling thread's own QoS class, with no pointers.
        unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INITIATED, 0); }
    }

    /// `QOS_CLASS_USER_INTERACTIVE` from `sys/qos.h`.
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;

    pub fn lower() {
        // SAFETY: sets the calling thread's own QoS class; no pointers.
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
        }
    }

    pub fn raise() {
        // SAFETY: sets the calling thread's own QoS class; no pointers.
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

#[cfg(not(target_vendor = "apple"))]
mod raise_none {
    #[derive(Clone, Copy, Debug)]
    pub struct Thread;
    #[derive(Debug)]
    pub struct Override;
    pub fn current() -> Thread { Thread }
    pub fn raise_to_load(_thread: Thread) -> Override { Override }
    pub fn end_raise(_over: &mut Override) {}
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp {
    pub use super::raise_none::*;

    pub fn raise() {}

    pub fn lower() {
        // SAFETY: plain priority change; on Linux `who = 0` is the calling
        // thread, not the whole process.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, super::NICE);
        }
    }
}

#[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
mod imp {
    pub use super::raise_none::*;

    pub fn lower() {}
    pub fn raise() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_a_quarter_of_the_cores_and_at_least_one() {
        assert_eq!(workers_from(None, 16), 4);
        assert_eq!(workers_from(None, 10), 2);
        assert_eq!(workers_from(None, 3), 1);
        assert_eq!(workers_from(None, 1), 1);
        assert_eq!(workers_from(None, 0), 1);
        // A process that is a load itself keeps two cores free.
        assert_eq!([1, 2, 4, 10, 16].map(load_workers), [1, 1, 2, 8, 8]);
    }

    #[test]
    fn the_switch_sets_the_cap_within_the_cores() {
        assert_eq!(workers_from(Some("3"), 16), 3);
        assert_eq!(workers_from(Some(" 6 "), 16), 6);
        assert_eq!(workers_from(Some("64"), 8), 8);
        assert_eq!(workers_from(Some("1"), 1), 1);
    }

    #[test]
    fn a_zero_or_bad_value_keeps_the_default() {
        assert_eq!(workers_from(Some("0"), 16), 4);
        assert_eq!(workers_from(Some(""), 16), 4);
        assert_eq!(workers_from(Some("all"), 16), 4);
        assert_eq!(workers_from(Some("-2"), 16), 4);
    }

    #[test]
    fn a_spawned_thread_runs_named() {
        let name = spawn("bg-test", || std::thread::current().name().map(str::to_owned))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(name.as_deref(), Some("bg-test"));
        let sum: u32 = std::thread::scope(|s| {
            let hs: Vec<_> = (0..3u32)
                .map(|k| spawn_scoped(s, format!("bg-scoped-{k}"), move || k).unwrap())
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).sum()
        });
        assert_eq!(sum, 3);
    }

    #[test]
    fn an_every_thread_calls_until_it_stops() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut n = 0;
        every("bg-every", std::time::Duration::from_millis(1), move || {
            n += 1;
            tx.send(n).unwrap();
            if n == 3 { Flow::Stop } else { Flow::Continue }
        })
        .unwrap();
        let got: Vec<u32> = rx.iter().collect();
        assert_eq!(got, vec![1, 2, 3], "and its sender went with it");
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_raised_thread_runs_at_user_interactive_qos() {
        unsafe extern "C" {
            fn qos_class_self() -> u32;
        }
        let class = std::thread::spawn(|| {
            raise_current();
            // SAFETY: reads the calling thread's own class.
            unsafe { qos_class_self() }
        })
        .join()
        .unwrap();
        assert_eq!(class, 0x21);
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_load_from_a_background_thread_runs_at_user_initiated_qos() {
        unsafe extern "C" {
            fn qos_class_self() -> u32;
        }
        let class = spawn("parent", || {
            // SAFETY: reads the calling thread's own class.
            spawn_load("loader", || unsafe { qos_class_self() }).unwrap().join().unwrap()
        }).unwrap().join().unwrap();
        assert_eq!(class, 0x19);
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_spawned_thread_runs_at_utility_qos() {
        unsafe extern "C" {
            fn qos_class_self() -> u32;
        }
        // SAFETY: reads the calling thread's own class.
        let class = spawn("bg-qos", || unsafe { qos_class_self() }).unwrap().join().unwrap();
        assert_eq!(class, 0x11);
    }
}
