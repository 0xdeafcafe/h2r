//! One shader module per distinct WGSL source and device, for the process.
//! A map's materials repeat a few hundred generated programs across models,
//! sets and passes; naga parses, validates and translates each source on
//! `create_shader_module`, so the load threads made the same module over
//! and over (docs/rewrites/native-render/objects/native-objects.md, "Shared program resources").
//! A load that asks for its sources one at a time hands them to a
//! [`Prewarm`] first, whose workers parse distinct sources side by side.
//! Pipelines still differ per layout and live in `pipelines`.

use std::sync::atomic::{AtomicU64, Ordering};

static PARSED: AtomicU64 = AtomicU64::new(0);
static REUSED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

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
/// device refused. A source a [`Prewarm`] worker parsed counts as parsed
/// once; its first ask is that parse's, not a reuse.
pub fn counters() -> impl Iterator<Item = (&'static str, u64)> {
    [
        ("native_shader_module_parsed", PARSED.load(Ordering::Relaxed)),
        ("native_shader_module_reused", REUSED.load(Ordering::Relaxed)),
        ("native_shader_module_refused", REFUSED.load(Ordering::Relaxed)),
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

    /// A source's module, made once.
    #[derive(Default)]
    pub(super) struct Entry {
        pub(super) module: OnceLock<Option<wgpu::ShaderModule>>,
        /// Made by a [`Prewarm`] worker and not asked for since: the first
        /// ask is the parse the worker made ahead of it, not one avoided,
        /// so it does not count as reused.
        pub(super) unasked: AtomicBool,
        /// How many times naga parsed this source: one once made.
        pub(super) parses: AtomicU64,
    }

    pub(super) type Slot = Arc<Entry>;

    /// Per key the device the module belongs to and the module's slot. A
    /// slot is filled outside the map's lock, by whichever thread asks
    /// first; the others block on it rather than parse the same source.
    static MODULES: Mutex<Option<HashMap<u128, (wgpu::Device, Slot)>>> = Mutex::new(None);

    pub(super) fn slot(device: &wgpu::Device, key: u128) -> Slot {
        let mut guard = MODULES.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        match map.get(&key) {
            Some((owner, slot)) if owner == device => Arc::clone(slot),
            _ => {
                let slot = Slot::default();
                map.insert(key, (device.clone(), Arc::clone(&slot)));
                slot
            }
        }
    }

    /// `slot`'s module, parsed here when no thread has made it yet, and
    /// whether this call made it. A worker's make (`ahead`) marks the
    /// module unasked before the slot completes, so a thread waiting on
    /// the slot sees the mark.
    fn make(slot: &Entry, device: &wgpu::Device, label: &'static str, source: &str, ahead: bool) -> (Option<wgpu::ShaderModule>, bool) {
        let mut made = false;
        let module = slot.module.get_or_init(|| {
            made = true;
            let module = gfx::program::validated_resource(device, || {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(label),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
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

    /// The module for `source` on `device`, made (parsed and validated) the
    /// first time and shared after. `None` when the device refuses it.
    pub fn module(device: &wgpu::Device, label: &'static str, source: &str) -> Option<wgpu::ShaderModule> {
        let slot = slot(device, key(source));
        let (module, made) = make(&slot, device, label, source, false);
        if !made && !slot.unasked.swap(false, Ordering::Relaxed) {
            REUSED.fetch_add(1, Ordering::Relaxed);
        }
        module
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
    /// Dropping it stops the workers after their current parse and joins
    /// them; a source not reached is made when it is asked for.
    pub struct Prewarm {
        send: Option<mpsc::Sender<String>>,
        stop: Arc<AtomicBool>,
        sent: HashSet<u128>,
        workers: Vec<background::Job<()>>,
    }

    impl Prewarm {
        /// `threads` workers making modules on `device` under `label`,
        /// lowered as the loads are (`background::spawn`). With none,
        /// [`Self::submit`] does nothing and every source is made by its
        /// first asker.
        pub fn start(device: &wgpu::Device, label: &'static str, threads: usize) -> Self {
            let (send, receive) = mpsc::channel::<String>();
            let receive = Arc::new(Mutex::new(receive));
            let stop = Arc::new(AtomicBool::new(false));
            let workers: Vec<_> = (0..threads)
                .filter_map(|n| {
                    let (device, receive, stop) = (device.clone(), Arc::clone(&receive), Arc::clone(&stop));
                    background::spawn(format!("shader modules {n}"), move || {
                        let _scope = mem_watch::scope(WORKER_TAGS[n % WORKER_TAGS.len()]);
                        loop {
                            let next = receive.lock().unwrap_or_else(|e| e.into_inner()).recv();
                            let Ok(source) = next else { break };
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let slot = slot(&device, key(&source));
                            if slot.module.get().is_none() {
                                make(&slot, &device, label, &source, true);
                            }
                        }
                    })
                    .ok()
                })
                .collect();
            Self { send: (!workers.is_empty()).then_some(send), stop, sent: HashSet::new(), workers }
        }

        /// Queues `source` for a worker, once per prewarm.
        pub fn submit(&mut self, source: String) {
            let Some(send) = &self.send else { return };
            if self.sent.insert(key(&source)) {
                let _ = send.send(source);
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
        }
    }
}

#[cfg(feature = "gpu")]
pub use gpu::{Prewarm, module};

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
        assert_eq!(gpu::slot(&ctx.device, key(src)).parses.load(Ordering::Relaxed), 1);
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
    /// while the second is, as on the serial path.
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
            prewarm.submit(source.clone());
        }
        prewarm.finish();
        assert!(PARSED.load(Ordering::Relaxed) - p0 >= n as u64, "every source parsed");
        let mut made = Vec::new();
        for source in &sources {
            let slot = gpu::slot(device, key(source));
            assert_eq!(slot.parses.load(Ordering::Relaxed), 1, "{source}");
            assert!(slot.unasked.load(Ordering::Relaxed), "made ahead and not asked for yet");
            let ahead = slot.module.get().cloned().flatten().expect("the worker made it");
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
    /// without a module.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_source_asked_while_a_worker_makes_it_is_ready_for_both() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let sources = sources("asked while made", 24);
        let mut prewarm = Prewarm::start(device, "test", 4);
        for source in &sources {
            prewarm.submit(source.clone());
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
            let slot = gpu::slot(device, key(source));
            let made = slot.module.get().cloned().flatten().expect("the slot is made");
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
            prewarm.submit(source.clone());
        }
        drop(prewarm);
        for source in &sources {
            let slot = gpu::slot(device, key(source));
            assert!(slot.module.get().is_none(), "no worker made it");
            let first = module(device, "test", source).expect("valid");
            assert!(!slot.unasked.load(Ordering::Relaxed));
            assert_eq!(module(device, "test", source), Some(first));
            assert_eq!(slot.parses.load(Ordering::Relaxed), 1);
        }
    }
}
