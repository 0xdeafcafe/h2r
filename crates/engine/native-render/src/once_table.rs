//! A decode the object load's threads make once between them
//! ([`OnceTable`], what `stage_images::SharedDecodes` keeps its stage and
//! layered images in) and the counters of its asks ([`shared_counters`],
//! which `render.scene` lists). Pure: no device, no map.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// A decode the loads' threads make once between them: the table's slot
/// for a key is claimed by the first thread that asks, which decodes it
/// with no table lock held; the others take the same `Arc` once it is made.
pub struct OnceTable<K, V> {
    slots: Mutex<HashMap<K, Arc<OnceLock<Arc<V>>>>>,
}

impl<K, V> Default for OnceTable<K, V> {
    fn default() -> Self {
        Self { slots: Mutex::new(HashMap::new()) }
    }
}

/// How a [`OnceTable::get_or_decode`] ask was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// This asker decoded it.
    Decoded,
    /// Another asker had decoded it.
    Shared,
    /// Another asker was decoding it: this one waited for the result.
    Waited,
}

static DECODED: AtomicU64 = AtomicU64::new(0);
static SHARED: AtomicU64 = AtomicU64::new(0);
static WAITED: AtomicU64 = AtomicU64::new(0);

/// The counters, named as `render.scene` lists them: images and layered
/// bitmaps the object load's threads decoded, those they took from another
/// thread's decode instead of decoding again, and, of those, the asks that
/// waited for a decode still running. A bitmap decoded twice by the load
/// would show as more decodes than the load has distinct images.
pub fn shared_counters() -> impl Iterator<Item = (&'static str, u64)> {
    [
        ("native_stage_image_decoded", DECODED.load(Ordering::Relaxed)),
        ("native_stage_image_shared", SHARED.load(Ordering::Relaxed)),
        ("native_stage_image_waited", WAITED.load(Ordering::Relaxed)),
    ]
    .into_iter()
}

impl<K: std::hash::Hash + Eq, V> OnceTable<K, V> {
    /// The value for `key`, from `decode` when this is the first ask. The
    /// table's lock is held only to find or add the slot, never across
    /// `decode`; a second asker of a key being decoded blocks on that slot
    /// alone.
    pub fn get_or_decode(&self, key: K, decode: impl FnOnce() -> V) -> (Arc<V>, Claim) {
        let slot = {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            Arc::clone(slots.entry(key).or_default())
        };
        let pending = slot.get().is_none();
        let mut ran = false;
        let value = slot.get_or_init(|| {
            ran = true;
            Arc::new(decode())
        });
        let claim = match (ran, pending) {
            (true, _) => Claim::Decoded,
            (false, true) => Claim::Waited,
            (false, false) => Claim::Shared,
        };
        match claim {
            Claim::Decoded => DECODED.fetch_add(1, Ordering::Relaxed),
            Claim::Shared => SHARED.fetch_add(1, Ordering::Relaxed),
            Claim::Waited => {
                WAITED.fetch_add(1, Ordering::Relaxed);
                SHARED.fetch_add(1, Ordering::Relaxed)
            }
        };
        (Arc::clone(value), claim)
    }

    /// Forgets every slot (askers holding one keep theirs).
    pub fn clear(&self) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_claims_of_one_key_decode_once_and_share_one_arc() {
        use std::sync::atomic::AtomicUsize;
        let table = OnceTable::<(u32, u32), Vec<u8>>::default();
        let decodes = AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(8);
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        table.get_or_decode((1, 0), || {
                            decodes.fetch_add(1, Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(30));
                            vec![7; 16]
                        })
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(decodes.load(Ordering::SeqCst), 1);
        assert!(results.iter().all(|(value, _)| Arc::ptr_eq(value, &results[0].0)));
        assert_eq!(results.iter().filter(|(_, claim)| *claim == Claim::Decoded).count(), 1);
        // The ones that came during the decode waited for it.
        assert!(results.iter().any(|(_, claim)| *claim == Claim::Waited));
        // Another key is its own decode; a later ask of the first shares.
        let (other, claim) = table.get_or_decode((1, 1), || vec![1]);
        assert_eq!((claim, other.len()), (Claim::Decoded, 1));
        assert_eq!(table.get_or_decode((1, 0), || unreachable!()).1, Claim::Shared);
    }

    #[test]
    fn the_table_lock_is_not_held_across_a_decode() {
        let table = OnceTable::<u32, u32>::default();
        // A decode that asks for another key of the same table.
        let (outer, _) = table.get_or_decode(1, || *table.get_or_decode(2, || 20).0 + 1);
        assert_eq!(*outer, 21);
    }

    #[test]
    fn a_cleared_table_decodes_again_while_askers_keep_what_they_took() {
        let table = OnceTable::<u32, u32>::default();
        let (first, _) = table.get_or_decode(1, || 10);
        table.clear();
        let (second, claim) = table.get_or_decode(1, || 11);
        assert_eq!((*first, *second, claim), (10, 11, Claim::Decoded));
    }
}
