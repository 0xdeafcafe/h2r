//! The active world's Dynamic cluster constants, for tooling
//! (docs/engine/native-render/lighting/dynamic-cluster-light.md): the world
//! load publishes the set it draws with ([`publish`]) and a map unload
//! withdraws it ([`withdraw`]); Studio reads it through [`active`] and
//! edits it with `ClusterSet::set_cluster_override`. The set is the
//! renderer's own (`Arc<Mutex<..>>`), so an override applies at the next
//! frame; its `override_generation` tracks edits independently of the sky.
//!
//! [`install`] makes the active set the agent's [`ClusterStore`]
//! (docs/extensions/agent/agent-api-render.md, "render.cluster"). The
//! agent's revision holds both the publish generation and the set's
//! [`ClusterSet::override_generation`].

use crate::render_cluster::ClusterStore;
use agent_proto_render::{
    cluster_revision as revision,
    RenderCluster, RenderClusterLight, RenderClusterLightWhy, RenderClusterOverride, RenderClusterOverrideFile,
};
use native_render::cluster_light::{ClusterOverride, ClusterSet, LightPick, OverrideFile, SharedClusters, Why};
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

/// Registers the active set as `render.cluster.*`'s source.
pub fn install() {
    crate::render_agent::set_cluster_source(source);
}

fn source(f: &mut dyn FnMut(&mut dyn ClusterStore)) -> bool {
    let Some((map, publication, set)) = active() else { return false };
    let mut set = set.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut Store { map: &map, publication, set: &mut set });
    true
}

struct Store<'a> {
    map: &'a str,
    publication: u64,
    set: &'a mut ClusterSet,
}

fn light(l: &LightPick) -> RenderClusterLight {
    let why = match l.why {
        Why::Strongest => RenderClusterLightWhy::Strongest,
        Why::Override => RenderClusterLightWhy::Override,
    };
    RenderClusterLight { id: l.id, strength: l.strength, why }
}

fn to_wire(o: ClusterOverride) -> RenderClusterOverride {
    RenderClusterOverride { hemi: o.hemi, bounce: o.bounce, lights: o.lights }
}

fn to_native(o: &RenderClusterOverride) -> ClusterOverride {
    ClusterOverride { hemi: o.hemi, bounce: o.bounce, lights: o.lights.clone() }
}

impl ClusterStore for Store<'_> {
    fn map(&self) -> String {
        self.map.to_owned()
    }

    fn revision(&self) -> u64 {
        revision(self.publication, self.set.override_generation())
    }

    fn count(&self) -> u32 {
        self.set.records().len() as u32
    }

    fn cluster(&self, index: u32) -> Option<RenderCluster> {
        let c = self.set.info(index as usize)?;
        Some(RenderCluster {
            index,
            openness: c.openness,
            upper: c.upper,
            ground: c.ground,
            bounce: c.bounce,
            lights: c.lights.iter().map(light).collect(),
            spare: c.spare.iter().map(light).collect(),
            edit: self.file().clusters.into_iter().find(|(i, _)| *i == index).map(|(_, o)| o),
        })
    }

    fn at(&self, point: [f32; 3]) -> Vec<u32> {
        self.set.at(point).into_iter().map(|i| i as u32).collect()
    }

    fn file(&self) -> RenderClusterOverrideFile {
        let f = self.set.overrides_file(self.map);
        RenderClusterOverrideFile { map: f.map, clusters: f.clusters.into_iter().map(|(i, o)| (i, to_wire(o))).collect() }
    }

    fn replace(&mut self, file: &RenderClusterOverrideFile) {
        let native = OverrideFile {
            map: file.map.clone(),
            clusters: file.clusters.iter().map(|(i, o)| (*i, to_native(o))).collect(),
        };
        // The caller checked the map, so the set takes it.
        let applied = self.set.apply_overrides_file(self.map, &native);
        debug_assert!(applied, "a file of another map reached the store");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::cluster_light::{ClusterFixed, MAX_BOUNCE_SCALE, MAX_LIGHTS, PlacedLight, SkyFollow};
    use std::sync::{Arc, Mutex};

    /// What the agent's source reads now.
    fn sourced() -> Option<(String, u64)> {
        let mut out = None;
        source(&mut |s| out = Some((s.map(), s.revision())));
        out
    }

    #[test]
    fn the_store_reads_and_replaces_the_sets_overrides() {
        assert_eq!(MAX_LIGHTS, agent_proto_render::CLUSTER_MAX_LIGHTS);
        assert_eq!(MAX_BOUNCE_SCALE, agent_proto_render::CLUSTER_MAX_BOUNCE_SCALE);
        let lamp = PlacedLight { id: 9, position: [0.0; 3], colour: [1.0; 3], range: 4.0, bake_only: true };
        let mut set = ClusterSet::new(&[ClusterFixed { openness: 1.0, lights: vec![lamp], bounds: Some([-1.0, 1.0, -1.0, 1.0, -1.0, 1.0]) }]);
        let mut store = Store { map: "lockout", publication: 1, set: &mut set };
        assert_eq!((store.count(), store.at([0.0; 3])), (1, vec![0]));
        let before = store.revision();
        let edit = RenderClusterOverride { hemi: None, bounce: Some(2.0), lights: Some(Vec::new()) };
        store.replace(&RenderClusterOverrideFile { map: "lockout".into(), clusters: vec![(0, edit.clone())] });
        let written = store.revision();
        assert!(written > before);
        let c = store.cluster(0).unwrap();
        assert_eq!((c.edit, c.lights.len(), c.spare.len()), (Some(edit), 0, 1));
        assert!(store.cluster(1).is_none());
        // The frame that follows the override rewrites the record.
        assert!(store.set.follow(&SkyFollow::default()));
        assert_eq!(store.revision(), written, "sky motion leaves overrides unchanged");
    }

    #[test]
    fn a_later_publication_is_above_any_generation_of_an_earlier_one() {
        assert!(revision(2, 0) > revision(1, u64::from(u32::MAX)));
        assert!(revision((1 << 21) - 1, u64::from(u32::MAX)) < 1 << 53);
    }

    #[test]
    fn the_wire_file_serializes_as_the_native_one() {
        let o = ClusterOverride { hemi: Some([[1.0; 3], [0.5; 3]]), bounce: None, lights: Some(vec![2]) };
        let native = OverrideFile { map: "m".into(), clusters: vec![(3, o.clone())] };
        let wire = RenderClusterOverrideFile { map: "m".into(), clusters: vec![(3, to_wire(o))] };
        assert_eq!(serde_json::to_value(native).unwrap(), serde_json::to_value(wire).unwrap());
    }

    #[test]
    fn a_published_set_is_active_until_withdrawn() {
        // The state is process-wide: this test is its only writer.
        let set: SharedClusters = Arc::new(Mutex::new(ClusterSet::new(&[])));
        publish("a10", Arc::clone(&set));
        let (named, revised) = sourced().expect("a source");
        assert_eq!(named, "a10");
        let (map, first, got) = active().expect("published");
        assert_eq!(map, "a10");
        assert!(Arc::ptr_eq(&got, &set));
        publish("a30", Arc::clone(&set));
        assert!(active().unwrap().1 > first, "each publish is a new generation");
        assert!(sourced().unwrap().1 > revised, "the same set published again is a new revision");
        let other: SharedClusters = Arc::new(Mutex::new(ClusterSet::new(&[])));
        withdraw_set(&other);
        assert!(active().is_some(), "another world's unload leaves it");
        withdraw_set(&set);
        assert!(active().is_none());
        publish("a50", Arc::clone(&set));
        withdraw();
        assert!(active().is_none());
        assert!(sourced().is_none());
    }
}
