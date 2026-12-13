//! `render.cluster.*`: Lighting Dynamic's per-cluster constants and their
//! hand edits (docs/extensions/agent/agent-api-render.md,
//! "render.cluster"). [`RenderClusterOverride`] and
//! [`RenderClusterOverrideFile`] serialize as
//! `native_render::cluster_light`'s `ClusterOverride` and `OverrideFile`
//! do, so a saved file is the same bytes either way.

use serde::{Deserialize, Serialize};

/// The publish generation above the set's own, so no two publications share
/// a revision, the same set published again included. Below 2^53 (exact as
/// a JSON number) for 2^21 publications.
pub fn cluster_revision(publication: u64, generation: u64) -> u64 {
    (publication << 32) | (generation & u64::from(u32::MAX))
}

/// True for a freshly published set that has received no edits.
pub fn fresh_cluster_set(previous: u64, current: u64) -> bool {
    previous >> 32 != current >> 32 && current as u32 == 0
}

/// The most lights a cluster's record holds (`cluster_light::MAX_LIGHTS`).
pub const CLUSTER_MAX_LIGHTS: usize = 4;
/// The largest bounce scale (`cluster_light::MAX_BOUNCE_SCALE`).
pub const CLUSTER_MAX_BOUNCE_SCALE: f32 = 4.0;

/// A hand edit of one cluster's record. An absent part is as built.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderClusterOverride {
    /// `[upper, lower]` hemisphere colours, linear page units, 0 and up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hemi: Option<[[f32; 3]; 2]>,
    /// A scale on the bounce, 0 to [`CLUSTER_MAX_BOUNCE_SCALE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce: Option<f32>,
    /// The lights the record holds, by id, in order; empty holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lights: Option<Vec<u32>>,
}

/// A map's overrides: `clusters` is `[index, override]` pairs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderClusterOverrideFile {
    pub map: String,
    pub clusters: Vec<(u32, RenderClusterOverride)>,
}

/// Why a light is in a cluster's record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderClusterLightWhy {
    Strongest,
    Override,
}

/// One light of a cluster.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RenderClusterLight {
    /// The light's id, unique in the map.
    pub id: u32,
    /// Luminance times range.
    pub strength: f32,
    pub why: RenderClusterLightWhy,
}

/// One cluster's record as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderCluster {
    pub index: u32,
    /// Portal openness, 0 shut to 1 open to the sky.
    pub openness: f32,
    pub upper: [f32; 3],
    pub ground: [f32; 3],
    pub bounce: [f32; 3],
    /// The lights in the record, in order.
    pub lights: Vec<RenderClusterLight>,
    /// Lights the cluster could take but does not hold.
    pub spare: Vec<RenderClusterLight>,
    /// The override in force, `null` for none.
    #[serde(rename = "override")]
    pub edit: Option<RenderClusterOverride>,
}

/// `render.cluster.info`: the cluster at `index`, or those whose bounds
/// hold the world point `at`; with neither, no cluster (the map, revision
/// and count alone).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderClusterInfoParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f32; 3]>,
}

/// `render.cluster.info`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderClusterInfo {
    /// The loaded map, which the clusters are of.
    pub map: String,
    /// What a write names to show it saw these overrides.
    pub revision: u64,
    /// The map's cluster count; indices are below it.
    pub count: u32,
    pub clusters: Vec<RenderCluster>,
}

/// `render.cluster.override`'s params, by `action`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderClusterOverrideParams {
    /// Read one cluster's override. `map`, when given, must be the loaded one.
    Get {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map: Option<String>,
        index: u32,
    },
    /// Replace one cluster's override (parts left out return to as built).
    Set {
        map: String,
        revision: u64,
        index: u32,
        #[serde(rename = "override")]
        edit: RenderClusterOverride,
    },
    /// Remove one cluster's override.
    Clear {
        map: String,
        revision: u64,
        index: u32,
    },
}

/// `render.cluster.override`'s answer: the override now in force.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderClusterOverrideReply {
    pub map: String,
    pub revision: u64,
    pub index: u32,
    #[serde(rename = "override")]
    pub edit: Option<RenderClusterOverride>,
}

/// `render.cluster.file`'s params, by `action`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RenderClusterFileParams {
    /// Read every override. `map`, when given, must be the loaded one.
    Get {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map: Option<String>,
    },
    /// Replace every override with `file`'s; an empty `clusters` clears all.
    Apply {
        revision: u64,
        file: RenderClusterOverrideFile,
    },
}

/// `render.cluster.file`'s answer: the overrides now in force.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderClusterFileReply {
    pub revision: u64,
    pub file: RenderClusterOverrideFile,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn a_file_is_the_native_stores_shape() {
        let text = json!({ "map": "lockout", "clusters": [[3, { "bounce": 2.0 }], [7, { "lights": [] }]] });
        let file: RenderClusterOverrideFile = serde_json::from_value(text.clone()).unwrap();
        assert_eq!(file.clusters[0].0, 3);
        assert_eq!(file.clusters[1].1.lights, Some(Vec::new()));
        assert_eq!(serde_json::to_value(&file).unwrap(), text);
    }

    #[test]
    fn params_are_tagged_by_action_and_refuse_unknown_fields() {
        let parse = |v: Value| serde_json::from_value::<RenderClusterOverrideParams>(v);
        let set = json!({ "action": "set", "map": "m", "revision": 4, "index": 1, "override": { "bounce": 0.5 } });
        assert_eq!(
            serde_json::to_value(parse(set.clone()).unwrap()).unwrap(),
            set
        );
        assert!(
            parse(json!({ "action": "clear", "map": "m", "index": 1 })).is_err(),
            "a write names a revision"
        );
        assert!(parse(json!({ "action": "get", "index": 1, "bogus": 1 })).is_err());
        assert!(parse(json!({ "index": 1 })).is_err(), "no action");
        let e = serde_json::from_value::<RenderClusterOverride>(json!({ "hemisphere": 1 }));
        assert!(e.is_err());
    }
}
