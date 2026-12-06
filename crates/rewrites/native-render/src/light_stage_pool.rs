//! The light passes' stage textures, one upload per image
//! (docs/rewrites/native-render/lighting/native-lights.md, "Stage textures").
//!
//! A material's light passes (layers 12 and 13, the receivers of layer 11
//! with their Sharp and local programs, layer 14, the casters of layer 10)
//! are separate GPU passes ([`crate::light_gpu::LightGpu`]), one per
//! program, and a new light type adds programs for every material it
//! reaches. Each pass once uploaded its own copy of every bitmap it
//! samples, so the same bump map sat on the GPU once per program: in
//! Lighting Dynamic, where every typed light also gets receivers, that
//! grew by gigabytes as new lights came into view. The pool gives every
//! pass that samples an image the one texture.
//!
//! | Entry | Kept |
//! |---|---|
//! | Leased (a live pass holds its [`Lease`]) | always: freeing it would free nothing, and the next pass would upload a copy |
//! | Idle (no pass holds it) | least recently used first out, past [`IDLE_BUDGET`] bytes |
//!
//! So the pool's bytes are the live passes' distinct images plus at most
//! [`IDLE_BUDGET`]: bounded by the map's lit images, not by lights.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Weak};

/// Bytes of idle textures the pool keeps for passes made later: 256 MiB.
pub const IDLE_BUDGET: u64 = 256 << 20;

/// What a pass holds while it samples a pooled texture: the entry stays
/// while any lease on it lives.
#[derive(Clone, Debug)]
pub struct Lease(#[allow(dead_code)] Arc<()>);

struct Entry<V> {
    value: V,
    bytes: u64,
    lease: Weak<()>,
    used: u64,
}

impl<V> Entry<V> {
    fn idle(&self) -> bool {
        self.lease.strong_count() == 0
    }
}

/// Values by key with their bytes, shared while leased, idle ones kept to
/// a byte budget (least recently used out first).
pub struct StagePool<K, V> {
    entries: HashMap<K, Entry<V>>,
    budget: u64,
    clock: u64,
    gauge: Option<mem_watch::Gauge>,
}

static BYTES: mem_watch::Counter = mem_watch::Counter::new("native.light_stage_texture_bytes");

impl<K: Hash + Eq + Clone, V: Clone> StagePool<K, V> {
    /// A pool keeping at most `budget` bytes of idle entries.
    pub fn new(budget: u64) -> Self {
        Self { entries: HashMap::new(), budget, clock: 0, gauge: None }
    }

    /// The game's pool: [`IDLE_BUDGET`], its bytes reported as
    /// `native.light_stage_texture_bytes` (`mem.probes`).
    pub fn tracked() -> Self {
        Self { gauge: Some(BYTES.track(0)), ..Self::new(IDLE_BUDGET) }
    }

    /// The value at `key` and a lease that keeps it, made by `make` (the
    /// value and its bytes) when the pool has none; `None` when `make`
    /// gives none.
    pub fn get_or_make(&mut self, key: K, make: impl FnOnce() -> Option<(V, u64)>) -> Option<(V, Lease)> {
        self.clock += 1;
        let clock = self.clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = clock;
            let lease = match entry.lease.upgrade() {
                Some(lease) => lease,
                None => {
                    let lease = Arc::new(());
                    entry.lease = Arc::downgrade(&lease);
                    lease
                }
            };
            return Some((entry.value.clone(), Lease(lease)));
        }
        let (value, bytes) = make()?;
        let lease = Arc::new(());
        self.entries.insert(key, Entry { value: value.clone(), bytes, lease: Arc::downgrade(&lease), used: clock });
        // The new entry is leased, so the trim never takes it.
        self.trim();
        Some((value, Lease(lease)))
    }

    /// Drops the entries `stale` names (an edited image's), leased or
    /// not: the passes holding them keep their textures, and the next
    /// pass makes its own from the edited image.
    pub fn forget(&mut self, mut stale: impl FnMut(&K) -> bool) {
        self.entries.retain(|k, _| !stale(k));
        self.report();
    }

    /// Frees idle entries, least recently used first, until their bytes
    /// fit the budget.
    pub fn trim(&mut self) {
        let mut idle: Vec<(u64, u64, K)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.idle())
            .map(|(k, e)| (e.used, e.bytes, k.clone()))
            .collect();
        let mut idle_bytes: u64 = idle.iter().map(|(_, b, _)| b).sum();
        if idle_bytes > self.budget {
            idle.sort_by_key(|(used, ..)| *used);
            for (_, bytes, key) in idle {
                if idle_bytes <= self.budget {
                    break;
                }
                self.entries.remove(&key);
                idle_bytes -= bytes;
            }
        }
        self.report();
    }

    fn report(&mut self) {
        let total = self.bytes();
        if let Some(gauge) = self.gauge.as_mut() {
            gauge.set(total);
        }
    }

    /// The bytes of every entry the pool holds.
    pub fn bytes(&self) -> u64 {
        self.entries.values().map(|e| e.bytes).sum()
    }

    /// The bytes of the entries no pass holds.
    pub fn idle_bytes(&self) -> u64 {
        self.entries.values().filter(|e| e.idle()).map(|e| e.bytes).sum()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The bytes `texture` takes on the device: every level of every layer at
/// its format's block size.
pub fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let format = texture.format();
    let (bw, bh) = format.block_dimensions();
    let block = u64::from(format.block_copy_size(None).unwrap_or(4));
    let layers = u64::from(texture.depth_or_array_layers());
    (0..texture.mip_level_count())
        .map(|level| {
            let w = (texture.width() >> level).max(1).div_ceil(bw);
            let h = (texture.height() >> level).max(1).div_ceil(bh);
            u64::from(w) * u64::from(h) * block * layers
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    /// Many passes of one image share one upload; before the pool each
    /// pass made its own, so the count grew with the passes.
    #[test]
    fn passes_of_one_image_share_one_upload() {
        let mut pool: StagePool<(u32, u32), u32> = StagePool::new(0);
        let mut uploads = 0;
        let mut leases = Vec::new();
        for _pass in 0..1000 {
            let (value, lease) = pool
                .get_or_make((7, 0), || {
                    uploads += 1;
                    Some((uploads, 5 * MB))
                })
                .unwrap();
            assert_eq!(value, 1);
            leases.push(lease);
        }
        assert_eq!(uploads, 1);
        assert_eq!(pool.bytes(), 5 * MB);
    }

    /// A stream of new lights' passes, each pass dropped after use (its
    /// variant retired): the pool holds the budget at most, never one
    /// copy per pass.
    #[test]
    fn idle_images_stay_within_the_budget_least_recently_used_out() {
        let mut pool: StagePool<u32, ()> = StagePool::new(10 * MB);
        for image in 0..100 {
            let (_, lease) = pool.get_or_make(image, || Some(((), 4 * MB))).unwrap();
            drop(lease);
            pool.trim();
            assert!(pool.idle_bytes() <= 10 * MB, "{} idle bytes after image {image}", pool.idle_bytes());
        }
        assert_eq!(pool.len(), 2, "the two most recent fit");
        let mut made = false;
        pool.get_or_make(99, || {
            made = true;
            Some(((), 4 * MB))
        });
        assert!(!made, "the most recent idle image is kept for the next pass");
    }

    /// A leased image is never trimmed, however far over budget: freeing it
    /// would free nothing while a pass holds the texture.
    #[test]
    fn leased_images_are_kept_and_forget_drops_edited_ones() {
        let mut pool: StagePool<u32, ()> = StagePool::new(0);
        let (_, held) = pool.get_or_make(1, || Some(((), 8 * MB))).unwrap();
        pool.get_or_make(2, || Some(((), 8 * MB))).map(drop);
        pool.trim();
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.bytes(), 8 * MB);
        pool.forget(|k| *k == 1);
        assert!(pool.is_empty());
        drop(held);
        let mut made = false;
        pool.get_or_make(1, || {
            made = true;
            Some(((), 8 * MB))
        });
        assert!(made, "a forgotten image is made again");
    }

    #[test]
    fn a_refused_make_leaves_nothing() {
        let mut pool: StagePool<u32, ()> = StagePool::new(MB);
        assert!(pool.get_or_make(3, || None).is_none());
        assert!(pool.is_empty());
    }
}
