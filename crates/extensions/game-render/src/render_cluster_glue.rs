//! The active world's Dynamic cluster constants, for tooling
//! (docs/engine/native-render/lighting/dynamic-cluster-light.md): the world
//! load publishes the set it draws with ([`publish`]) and a map unload
//! withdraws it ([`withdraw`]); Studio reads it through [`active`] and
//! edits it with `ClusterSet::set_cluster_override`. The set is the
//! renderer's own (`Arc<Mutex<..>>`), so an override applies at the next
//! frame; its `generation` tells a tool its view is stale.

use native_render::cluster_light::SharedClusters;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

struct Active {
    map: String,
    generation: u64,
    set: SharedClusters,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);
static PUBLISHED: AtomicU64 = AtomicU64::new(0);

/// Makes `set` the active world's, named `map`. Every publish is a new
/// generation, so a tool that held an earlier world's set knows to look
/// again.
pub fn publish(map: &str, set: SharedClusters) {
    let generation = PUBLISHED.fetch_add(1, Ordering::Relaxed) + 1;
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Active { map: map.to_owned(), generation, set });
}

/// Forgets the active set (a map unload).
pub fn withdraw() {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// [`withdraw`], but only if `set` is the active one: a world that unloads
/// after its successor published leaves the successor's.
pub fn withdraw_set(set: &SharedClusters) {
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    if active.as_ref().is_some_and(|a| std::sync::Arc::ptr_eq(&a.set, set)) {
        *active = None;
    }
}

/// The active world's map, its publish generation and set, if a world with
/// Dynamic cluster constants is loaded.
pub fn active() -> Option<(String, u64, SharedClusters)> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| (a.map.clone(), a.generation, std::sync::Arc::clone(&a.set)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::cluster_light::ClusterSet;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_published_set_is_active_until_withdrawn() {
        // The state is process-wide: this test is its only writer.
        let set: SharedClusters = Arc::new(Mutex::new(ClusterSet::new(&[])));
        publish("a10", Arc::clone(&set));
        let (map, first, got) = active().expect("published");
        assert_eq!(map, "a10");
        assert!(Arc::ptr_eq(&got, &set));
        publish("a30", Arc::clone(&set));
        assert!(active().unwrap().1 > first, "each publish is a new generation");
        let other: SharedClusters = Arc::new(Mutex::new(ClusterSet::new(&[])));
        withdraw_set(&other);
        assert!(active().is_some(), "another world's unload leaves it");
        withdraw_set(&set);
        assert!(active().is_none());
        publish("a50", Arc::clone(&set));
        withdraw();
        assert!(active().is_none());
    }
}
