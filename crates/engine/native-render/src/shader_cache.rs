//! One shader module per distinct WGSL source and device, for the process.
//! A map's materials repeat a few hundred generated programs across models,
//! sets and passes; naga parses, validates and translates each source on
//! `create_shader_module`, so the load threads made the same module over
//! and over (docs/engine/native-render/objects/native-objects.md, "Shared program resources").
//! A load that asks for its sources one at a time hands them to a
//! [`Prewarm`] first, whose workers parse distinct sources side by side.
//! Pipelines still differ per layout and live in `pipelines`.
//!
//! A wgpu module keeps the naga IR it was parsed from (wgpu's Metal
//! backend holds it to write MSL per pipeline), which came to about
//! 125 MiB over the few hundred live modules a map leaves behind. The
//! cache therefore keeps only each source, not its module: a module is
//! made on ask, and [`settle`] takes every made module back once no
//! pipeline work is left and no load is reading models. A pipeline asked
//! for after that (lazy creation is unchanged) makes the module again
//! from the kept source, once per quiet spell; at steady state nothing
//! is asked for and nothing is parsed twice.

use std::sync::atomic::{AtomicU64, Ordering};

static PARSED: AtomicU64 = AtomicU64::new(0);
static REUSED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
/// How many `Prewarm`s are live: a load is reading models while one is.
static PREWARMING: AtomicU64 = AtomicU64::new(0);

/// The cache's key for `source`: two independent FNV-1a 64 passes with the
/// length folded in. A collision would hand one program another's module,
/// so the key is 128 bits wide.
pub fn key(source: &str) -> u128 {
    let mut a = 0xcbf2_9ce4_8422_2325u64;
    let mut b = 0x9e37_79b9_7f4a_7c15u64 ^ source.len() as u64;
    for &byte in source.as_bytes() {
        a = (a ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(5);
    }
    (u128::from(a) << 64) | u128::from(b)
}

/// The counters, named as `render.scene` lists them: sources parsed by
/// naga, sources served from the cache (parses avoided), sources the
/// device refused, modules taken back by [`settle`]. A source a
/// [`Prewarm`] worker parsed counts as parsed once; its first ask is
/// that parse's, not a reuse.
pub fn counters() -> impl Iterator<Item = (&'static str, u64)> {
    [
        ("native_shader_module_parsed", PARSED.load(Ordering::Relaxed)),
        ("native_shader_module_reused", REUSED.load(Ordering::Relaxed)),
        ("native_shader_module_refused", REFUSED.load(Ordering::Relaxed)),
        ("native_shader_module_released", RELEASED.load(Ordering::Relaxed)),
    ]
    .into_iter()
}

/// `H2_SHADER_THREADS`: how many threads a load's `Prewarm` parses on.
/// `0` parses each source on the thread that first asks for it.
pub const THREADS_ENV: &str = "H2_SHADER_THREADS";

/// The most workers a `Prewarm` starts unless [`THREADS_ENV`] asks for
/// more: naga's peak memory is per parse.
pub const MAX_DEFAULT_THREADS: usize = 8;

/// The worker count for `value` (of [`THREADS_ENV`]) on `cpus` cores: the
/// number when it is one, at most `cpus`; else the cores less two (the
/// loader's and the game's), at least one, at most [`MAX_DEFAULT_THREADS`].
pub fn threads_from(value: Option<&str>, cpus: usize) -> usize {
    let cpus = cpus.max(1);
    match value.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) => n.min(cpus),
        None => cpus.saturating_sub(2).clamp(1, MAX_DEFAULT_THREADS),
    }
}

/// The worker count on this machine. The browser has one thread: none.
pub fn threads() -> usize {
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        return 0;
    }
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    threads_from(std::env::var(THREADS_ENV).ok().as_deref(), cpus)
}

#[cfg(feature = "gpu")]
mod gpu {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex, OnceLock, mpsc};

    /// One make of a source's module. Threads that ask while it parses
    /// block on it rather than parse the same source twice; a
    /// [`settle`] takes the whole cell, and the next ask makes a new one.
    type Generation = Arc<OnceLock<Option<wgpu::ShaderModule>>>;

    /// A source's module, made on ask and taken back by [`settle`].
    pub(crate) struct Entry {
        /// The source the module is made from: kept in place of the naga
        /// IR a live module holds, about a tenth the bytes, so a module
        /// dropped between loads can be made again.
        pub(super) source: Arc<str>,
        /// The label the module is (re)made with.
        label: &'static str,
        /// The kept source's bytes, under `native.shader_module_source_bytes`:
        /// what the cache costs between settles. Held for its drop, never read.
        _source_bytes: mem_watch::Gauge,
        /// The live module generation, or `None` once [`settle`] took it
        /// and before the next ask replaces it.
        pub(super) module: Mutex<Option<Generation>>,
        /// Made by a [`Prewarm`] worker and not asked for since: the first
        /// ask is the parse the worker made ahead of it, not one avoided,
        /// so it does not count as reused.
        pub(super) unasked: AtomicBool,
        /// How many times naga parsed this source: once per quiet spell.
        pub(super) parses: AtomicU64,
    }

    impl Entry {
        fn new(source: Arc<str>, label: &'static str) -> Self {
            static SOURCE_BYTES: mem_watch::Counter = mem_watch::Counter::new("native.shader_module_source_bytes");
            let source_bytes = SOURCE_BYTES.track(source.len() as u64);
            Self {
                source,
                label,
                _source_bytes: source_bytes,
                module: Mutex::new(None),
                unasked: AtomicBool::new(false),
                parses: AtomicU64::new(0),
            }
        }
    }

    pub(crate) type Slot = Arc<Entry>;

    impl Entry {
        /// The live module of the current generation, if the cache holds
        /// one (tests read it through [`held`] at the cache level).
        #[cfg(test)]
        pub(super) fn made(&self) -> Option<wgpu::ShaderModule> {
            self.module
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|cell| cell.get().and_then(|made| made.clone()))
        }
    }

    /// Per key the device the module belongs to and the module's slot. A
    /// slot is filled outside the map's lock, by whichever thread asks
    /// first; the others block on it rather than parse the same source.
    static MODULES: Mutex<Option<HashMap<u128, (wgpu::Device, Slot)>>> = Mutex::new(None);

    pub(super) fn slot(device: &wgpu::Device, key: u128, source: &str, label: &'static str) -> Slot {
        let mut guard = MODULES.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        match map.get(&key) {
            Some((owner, slot)) if owner == device => Arc::clone(slot),
            _ => {
                let slot = Arc::new(Entry::new(Arc::from(source), label));
                map.insert(key, (device.clone(), Arc::clone(&slot)));
                slot
            }
        }
    }

    /// `slot`'s module, parsed here when no thread has made it yet, and
    /// whether this call made it. A worker's make (`ahead`) marks the
    /// module unasked before the generation completes, so a thread
    /// waiting on it sees the mark. The parse runs outside the slot's
    /// lock: the [`Prewarm`] workers parse side by side, and askers of
    /// one generation block on its cell, not on the lock.
    fn make(slot: &Entry, device: &wgpu::Device, ahead: bool) -> (Option<wgpu::ShaderModule>, bool) {
        let cell = {
            let mut live = slot.module.lock().unwrap_or_else(|e| e.into_inner());
            match live.as_ref() {
                Some(cell) => Arc::clone(cell),
                None => {
                    let cell: Generation = Arc::new(OnceLock::new());
                    *live = Some(Arc::clone(&cell));
                    cell
                }
            }
        };
        let mut made = false;
        let module = cell.get_or_init(|| {
            made = true;
            let source = Arc::clone(&slot.source);
            let module = gfx::program::validated_resource(device, || {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(slot.label),
                    source: wgpu::ShaderSource::Wgsl((*source).into()),
                })
            });
            slot.parses.fetch_add(1, Ordering::Relaxed);
            if module.is_some() {
                PARSED.fetch_add(1, Ordering::Relaxed);
            } else {
                REFUSED.fetch_add(1, Ordering::Relaxed);
            }
            if ahead {
                slot.unasked.store(true, Ordering::Relaxed);
            }
            module
        });
        (module.clone(), made)
    }

    /// The module for `source` on `device`, made (parsed and validated)
    /// when no live generation serves the ask, and shared after. `None`
    /// when the device refuses it.
    pub fn module(device: &wgpu::Device, label: &'static str, source: &str) -> Option<wgpu::ShaderModule> {
        let slot = slot(device, key(source), source, label);
        let (module, made) = make(&slot, device, false);
        if !made && !slot.unasked.swap(false, Ordering::Relaxed) {
            REUSED.fetch_add(1, Ordering::Relaxed);
        }
        module
    }

    /// `slot`'s module for a pipeline build: the live one, or one made
    /// again from the kept source after a [`settle`].
    pub(crate) fn ask(slot: &Slot, device: &wgpu::Device) -> Option<wgpu::ShaderModule> {
        make(slot, device, false).0
    }

    /// The slot for a `module` its maker already compiled from `source`,
    /// parking the module there when no live generation holds one: the
    /// cache then owns the only handle and [`settle`] can take it back.
    /// A module made by [`module`] is already the cache's; the passed
    /// handle is then a second handle to the same module, dropped here.
    pub fn park(device: &wgpu::Device, label: &'static str, source: &str, module: wgpu::ShaderModule) -> Slot {
        let slot = slot(device, key(source), source, label);
        {
            let mut live = slot.module.lock().unwrap_or_else(|e| e.into_inner());
            if !live.as_ref().is_some_and(|cell| cell.get().is_some()) {
                *live = Some(Arc::new(OnceLock::from(Some(module))));
            }
        }
        slot
    }

    /// Takes back every made module of `device`, keeping the sources (to
    /// make the modules again), refusals (a refused source asks often and
    /// must not reparse) and generations still parsing. Handles already
    /// handed out keep their modules alive until their last pipeline is
    /// built; the wgpu resource, and with it the naga IR, frees when the
    /// last one drops. Returns how many modules it took.
    pub fn settle(device: &wgpu::Device) -> usize {
        let mut released = 0;
        let guard = MODULES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(map) = guard.as_ref() {
            for (owner, slot) in map.values() {
                if owner != device {
                    continue;
                }
                let mut live = slot.module.lock().unwrap_or_else(|e| e.into_inner());
                if live.as_ref().is_some_and(|cell| matches!(cell.get(), Some(Some(_)))) {
                    *live = None;
                    slot.unasked.store(false, Ordering::Relaxed);
                    released += 1;
                }
            }
        }
        RELEASED.fetch_add(released as u64, Ordering::Relaxed);
        released
    }

    /// Whether a load is reading models through a [`Prewarm`]: modules
    /// are not settled while one is.
    pub fn loading() -> bool {
        PREWARMING.load(Ordering::Relaxed) > 0
    }

    /// Whether the cache still holds the module for `source` on `device`.
    #[cfg(test)]
    pub(crate) fn held(device: &wgpu::Device, source: &str) -> bool {
        let guard = MODULES.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .and_then(|map| map.get(&key(source)))
            .is_some_and(|(owner, slot)| {
                owner == device
                    && slot.module.lock().unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .is_some_and(|cell| cell.get().is_some())
            })
    }

    /// How many times naga parsed `source` on `device`.
    #[cfg(test)]
    pub(crate) fn parses(device: &wgpu::Device, source: &str) -> u64 {
        let guard = MODULES.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .and_then(|map| map.get(&key(source)))
            .map_or(0, |(owner, slot)| {
                if owner == device { slot.parses.load(Ordering::Relaxed) } else { 0 }
            })
    }

    /// Each worker's heap tag. One tag per worker keeps the workers off
    /// one another's allocation counters: naga allocates for every token
    /// and node it parses and lowers, and one shared tag's two atomics
    /// would bounce between the cores on each allocation.
    const WORKER_TAGS: [&str; MAX_DEFAULT_THREADS] = [
        "render.shader_module.0", "render.shader_module.1", "render.shader_module.2", "render.shader_module.3",
        "render.shader_module.4", "render.shader_module.5", "render.shader_module.6", "render.shader_module.7",
    ];

    /// Makes the modules of the sources handed to it on worker threads,
    /// ahead of their first [`module`] ask, so a load that asks for its
    /// sources one by one on one thread finds them parsed side by side.
    /// The modules are the cache's own: an ask gets the module a worker
    /// made, a source no worker has reached is made by its asker (and
    /// skipped by the worker), and each source is parsed once either way.
    /// A load is reading models while a prewarm lives, so modules are
    /// not settled under one. Dropping it stops the workers after their
    /// current parse and joins them; a source not reached is made when
    /// it is asked for.
    pub struct Prewarm {
        send: Option<mpsc::Sender<Slot>>,
        label: &'static str,
        stop: Arc<AtomicBool>,
        sent: HashSet<u128>,
        workers: Vec<background::Job<()>>,
        /// The device the modules are made on, for the settle its drop
        /// asks for.
        device: wgpu::Device,
    }

    impl Prewarm {
        /// `threads` workers making modules on `device` under `label`,
        /// at the load's priority (`background::spawn_load`). With none,
        /// [`Self::submit`] does nothing and every source is made by its
        /// first asker.
        pub fn start(device: &wgpu::Device, label: &'static str, threads: usize) -> Self {
            PREWARMING.fetch_add(1, Ordering::Relaxed);
            let (send, receive) = mpsc::channel::<Slot>();
            let receive = Arc::new(Mutex::new(receive));
            let stop = Arc::new(AtomicBool::new(false));
            let workers: Vec<_> = (0..threads)
                .filter_map(|n| {
                    let (device, receive, stop) = (device.clone(), Arc::clone(&receive), Arc::clone(&stop));
                    background::spawn_load(format!("shader modules {n}"), move || {
                        let _scope = mem_watch::scope(WORKER_TAGS[n % WORKER_TAGS.len()]);
                        loop {
                            let next = receive.lock().unwrap_or_else(|e| e.into_inner()).recv();
                            let Ok(slot) = next else { break };
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let made = {
                                let live = slot.module.lock().unwrap_or_else(|e| e.into_inner());
                                live.as_ref().and_then(|cell| cell.get()).is_some()
                            };
                            if !made {
                                make(&slot, &device, true);
                            }
                        }
                    })
                    .ok()
                })
                .collect();
            Self { send: (!workers.is_empty()).then_some(send), label, stop, sent: HashSet::new(), workers, device: device.clone() }
        }

        /// Queues `source` for a worker, once per prewarm.
        pub fn submit(&mut self, source: impl AsRef<str>) {
            let Some(send) = &self.send else { return };
            let source = source.as_ref();
            let id = key(source);
            if self.sent.insert(id) {
                // The cache owns the one source copy. Workers receive a
                // handle and never hash or copy that source again.
                let _ = send.send(slot(&self.device, id, source, self.label));
            }
        }

        /// How many workers it started.
        pub fn workers(&self) -> usize {
            self.workers.len()
        }

        /// Waits until every queued source is made, then joins the workers.
        pub fn finish(mut self) {
            self.send = None;
            for worker in std::mem::take(&mut self.workers) {
                let _ = worker.join();
            }
        }
    }

    impl Drop for Prewarm {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.send = None;
            for worker in std::mem::take(&mut self.workers) {
                let _ = worker.join();
            }
            PREWARMING.fetch_sub(1, Ordering::Relaxed);
            // The load this prewarm read for is over: the modules it made
            // can go unless pipeline work is still queued.
            crate::pipelines::settle_when_idle(&self.device);
        }
    }
}

#[cfg(feature = "gpu")]
pub use gpu::{Prewarm, module};
#[cfg(feature = "gpu")]
pub(crate) use gpu::{Slot, ask, loading, park, settle};
#[cfg(all(test, feature = "gpu"))]
pub(crate) use gpu::{held, parses};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_sources_share_a_key_and_distinct_ones_do_not() {
        let a = "fn vs_main() {}";
        assert_eq!(key(a), key(&String::from(a)));
        assert_ne!(key(a), key("fn fs_main() {}"));
        assert_ne!(key("abc"), key("abd"));
        assert_ne!(key("abc"), key("abcd"));
        assert_ne!(key(""), key("\0"));
    }

    #[test]
    fn the_worker_count_leaves_two_cores_and_obeys_the_variable() {
        assert_eq!(threads_from(None, 10), 8);
        assert_eq!(threads_from(None, 6), 4);
        assert_eq!(threads_from(None, 2), 1);
        assert_eq!(threads_from(None, 1), 1);
        assert_eq!(threads_from(Some("x"), 4), 2);
        assert_eq!(threads_from(Some("0"), 10), 0);
        assert_eq!(threads_from(Some(" 3 "), 10), 3);
        assert_eq!(threads_from(Some("64"), 10), 10);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_second_ask_for_a_source_parses_nothing() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let src = "@vertex fn vs_main(@location(0) p: vec4f) -> @builtin(position) vec4f { return p; } // cache test";
        let (p0, r0) = (PARSED.load(Ordering::Relaxed), REUSED.load(Ordering::Relaxed));
        assert!(module(&ctx.device, "test", src).is_some());
        assert!(module(&ctx.device, "test", &String::from(src)).is_some());
        assert_eq!(gpu::slot(&ctx.device, key(src), src, "test").parses.load(Ordering::Relaxed), 1);
        assert!(PARSED.load(Ordering::Relaxed) - p0 >= 1);
        assert!(REUSED.load(Ordering::Relaxed) - r0 >= 1);
    }

    #[cfg(feature = "gpu")]
    fn sources(tag: &str, n: usize) -> Vec<String> {
        (0..n)
            .map(|k| format!("@vertex fn vs_main(@location(0) p: vec4f) -> @builtin(position) vec4f {{ return p * {k}.0; }} // {tag}"))
            .collect()
    }

    /// N sources made on a prewarm's workers, each submitted twice: each
    /// is parsed once (the slot's count and the `PARSED` counter), the
    /// asks after get the very module the worker made, distinct sources
    /// get distinct modules, and the first ask of each is not a reuse
    /// while the second is, as on the serial path. A load is still
    /// reading while the asks run (a second prewarm holds it), so the
    /// finished prewarm's drop does not settle the modules first.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_parallel_make_parses_each_source_once_and_serves_the_same_modules() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let n = 12;
        let sources = sources("parallel make", n);
        let p0 = PARSED.load(Ordering::Relaxed);
        let mut prewarm = Prewarm::start(device, "test", 4);
        assert_eq!(prewarm.workers(), 4);
        for source in sources.iter().chain(&sources) {
            prewarm.submit(source);
        }
        let _still_loading = Prewarm::start(device, "test", 0);
        prewarm.finish();
        assert!(PARSED.load(Ordering::Relaxed) - p0 >= n as u64, "every source parsed");
        let mut made = Vec::new();
        for source in &sources {
            let slot = gpu::slot(device, key(source), source, "test");
            assert_eq!(slot.parses.load(Ordering::Relaxed), 1, "{source}");
            assert!(slot.unasked.load(Ordering::Relaxed), "made ahead and not asked for yet");
            let ahead = slot.made().expect("the worker made it");
            let first = module(device, "test", source).expect("valid");
            assert!(!slot.unasked.load(Ordering::Relaxed), "the first ask claimed the worker's parse");
            let second = module(device, "test", &source.clone()).expect("valid");
            assert_eq!(first, ahead);
            assert_eq!(second, ahead);
            assert_eq!(slot.parses.load(Ordering::Relaxed), 1, "no ask parsed again");
            made.push(first);
        }
        for (i, a) in made.iter().enumerate() {
            for b in &made[i + 1..] {
                assert_ne!(a, b, "distinct sources, distinct modules");
            }
        }
    }

    /// Sources asked for by another thread while a prewarm's workers make
    /// them: whichever of the two reaches a slot first parses it, the other
    /// waits on the slot, and both end with the same valid module, parsed
    /// once. A worker that holds a slot never leaves its other user
    /// without a module. A load is still reading while the asserts run
    /// (a second prewarm holds it), so the finished prewarm's drop does
    /// not settle the modules first.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_source_asked_while_a_worker_makes_it_is_ready_for_both() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let sources = sources("asked while made", 24);
        let mut prewarm = Prewarm::start(device, "test", 4);
        let _still_loading = Prewarm::start(device, "test", 0);
        for source in &sources {
            prewarm.submit(source);
        }
        // The second user asks at once, in reverse order, so its asks meet
        // the workers' makes in flight.
        let asker = {
            let (device, sources) = (device.clone(), sources.clone());
            std::thread::spawn(move || {
                sources.iter().rev().map(|s| module(&device, "test", s).expect("valid")).collect::<Vec<_>>()
            })
        };
        prewarm.finish();
        let mut asked = asker.join().expect("the asker ends");
        asked.reverse();
        for (source, theirs) in sources.iter().zip(asked) {
            let slot = gpu::slot(device, key(source), source, "test");
            let made = slot.made().expect("the slot is made");
            assert_eq!(theirs, made, "the asker got the slot's module");
            assert_eq!(module(device, "test", source), Some(made), "a later ask gets it too");
            assert_eq!(slot.parses.load(Ordering::Relaxed), 1, "{source}");
        }
    }

    /// The same sources asked for serially (no prewarm) and on a prewarm
    /// of no workers: one parse each, as with workers.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_serial_make_parses_each_source_once_too() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let sources = sources("serial make", 6);
        let mut prewarm = Prewarm::start(device, "test", 0);
        assert_eq!(prewarm.workers(), 0);
        for source in &sources {
            prewarm.submit(source);
        }
        drop(prewarm);
        for source in &sources {
            let slot = gpu::slot(device, key(source), source, "test");
            assert!(slot.made().is_none(), "no worker made it");
            let first = module(device, "test", source).expect("valid");
            assert!(!slot.unasked.load(Ordering::Relaxed));
            assert_eq!(module(device, "test", source), Some(first));
            assert_eq!(slot.parses.load(Ordering::Relaxed), 1);
        }
    }

    /// A settle takes the made modules the cache holds, keeps the sources,
    /// and the next ask makes a module again: one parse per quiet spell,
    /// not one per process. A parked module is the cache's to take.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_settle_takes_the_modules_and_the_next_ask_makes_them_again() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let sources = sources("settled", 3);
        for source in &sources {
            assert!(module(device, "test", source).is_some());
            assert!(gpu::held(device, source), "the cache holds the made module");
        }
        assert_eq!(settle(device), sources.len(), "each made module is taken");
        for source in &sources {
            assert!(!gpu::held(device, source), "only the source is kept");
        }
        assert_eq!(settle(device), 0, "a second settle has nothing to take");
        let p0 = PARSED.load(Ordering::Relaxed);
        for source in &sources {
            assert!(module(device, "test", source).is_some(), "made again from the kept source");
            assert!(gpu::held(device, source));
        }
        assert!(PARSED.load(Ordering::Relaxed) - p0 >= sources.len() as u64, "each remade once");
        assert_eq!(
            gpu::slot(device, key(&sources[0]), &sources[0], "test").parses.load(Ordering::Relaxed),
            2,
            "one parse before the settle, one after"
        );
    }

    /// A module its maker compiled itself is parked in the cache and taken
    /// by a settle like one the cache parsed; a parked handle for a source
    /// the cache already holds is dropped in favour of the cache's own.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_parked_module_is_settleable_too() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let direct = sources("parked", 1).remove(0);
        let made = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test"),
            source: wgpu::ShaderSource::Wgsl(direct.as_str().into()),
        });
        park(device, "test", &direct, made);
        assert!(gpu::held(device, &direct), "the parked module is the cache's");
        let shared = sources("parked shared", 1).remove(0);
        let first = module(device, "test", &shared).expect("valid");
        park(device, "test", &shared, first);
        let slot = gpu::slot(device, key(&shared), &shared, "test");
        assert_eq!(slot.parses.load(Ordering::Relaxed), 1, "parking a held module parses nothing");
        assert_eq!(settle(device), 2);
        assert!(!gpu::held(device, &direct) && !gpu::held(device, &shared));
    }
}
