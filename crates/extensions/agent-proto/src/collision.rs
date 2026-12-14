//! `collision.*`: the native collision world's counters
//! (docs/extensions/agent/agent-api.md, "collision"; the entries are
//! docs/engine/sim-collision/collision-queries.md). Wire types only.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Method names. Game methods: `session.methods` lists them where the game
/// registered them (`agent::collision::install`).
pub mod method {
    /// The world's counters since start (no params → [`super::Stats`]).
    pub const STATS: &str = "collision.stats";

    /// Predict the whole-query result at the current tick, without scattering its writes.
    pub const TRACE: &str = "collision.trace";

    pub const SOURCES: &str = "collision.sources";
    pub const CLEAR_SOURCES: &str = "collision.sources.clear";

    pub const ALL: &[&str] = &[STATS, TRACE, SOURCES, CLEAR_SOURCES];
}

/// A world-space segment. Delta is a displacement in world units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceParams {
    pub start: [f32; 3],
    pub delta: [f32; 3],
    pub flags: u32,
}

/// The first or last structure leaf visited by the trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceLocation {
    pub leaf: i32,
    pub cluster: i16,
    pub bsp: i16,
}

/// The fields entry J computes, plus the mark slots it would write in each list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceResult {
    pub hit_type: u32,
    pub fraction: f32,
    pub position: [f32; 3],
    pub material: Option<u16>,
    pub plane: Option<[f32; 4]>,
    pub locations: [TraceLocation; 2],
    pub cluster_marks: Vec<u32>,
    pub instance_marks: Vec<u32>,
    pub object_marks: Vec<u32>,
}

/// `collision.stats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    /// One per monitored entry in contract order.
    pub entries: Vec<EntryStats>,
    /// Decode attempts since start and the number that failed.
    pub decodes: u64,
    pub decode_failures: u64,
    /// Times the world was dropped (map load, structure switch, snapshot
    /// load).
    pub flushes: u64,
    /// Decoded BSPs held, and charged map storage including index and BSP owners.
    pub bsps: u64,
    pub bytes: u64,
    /// Decoded MOPP programs held (entry F).
    #[serde(default)]
    pub mopps: u64,
    /// Actual capacities of BSP arrays, the packed cluster table and the
    /// MOPP trees.
    #[serde(default)]
    pub array_bytes: u64,
    #[serde(default)]
    pub budget_bytes: u64,
    /// Times the active map switched to scalar ring reads.
    #[serde(default)]
    pub ring_fallbacks: u64,
    /// Location queries using the live cluster word for lack of space.
    #[serde(default)]
    pub cluster_budget_reads: u64,
    /// The x87 precision control seen at the vector-test entries.
    pub precision: Precision,
    /// Entry I's convex casts by shape (`polygon`, `vertices`, `sphere`,
    /// `capsule`, `box`, `triangle`) and `swept`, those reached through a
    /// sweep shape.
    #[serde(default)]
    pub convex_casts: BTreeMap<String, u64>,
    /// Entry I's parity arm: the native ray walk against the guest's.
    #[serde(default)]
    pub ray: RayParity,
    #[serde(default)]
    pub vector: VectorParity,
    #[serde(default)]
    pub context: VectorParity,
    #[serde(default)]
    pub instance: VectorParity,
    #[serde(default)]
    pub flood: VectorParity,
    #[serde(default)]
    pub visit: VectorParity,
    #[serde(default)]
    pub query: VectorParity,
    /// The live hull faces' path in entry I's collector (`sim_collision::live_faces`).
    #[serde(default)]
    pub live: LiveStats,
}

/// Entry I's live hull faces, since boot. A ground added to a running match
/// reaches a wheel's ray only through these steps, so each counts where it
/// happens: `offered - children - stale` is keys whose child never came.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveStats {
    /// Collector casts that asked for live keys: the tree was spent and live
    /// hull bodies were registered and a face was held.
    pub casts: u64,
    /// Of those, casts over a collection that is not the level's, so the
    /// live faces were skipped.
    pub not_level: u64,
    /// Live keys handed to the walk's callbacks.
    pub offered: u64,
    /// Live children answered with a face's polygon.
    pub children: u64,
    /// Live children answered with the empty shape: the face was no longer
    /// published.
    pub stale: u64,
    /// Child casts on a live face that shortened the ray's fraction.
    pub hits: u64,
    /// Bails in the live path (gathering the keys, writing a child).
    pub bails: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VectorParity {
    pub matched: u64,
    pub mismatched: u64,
    pub unverified: BTreeMap<String, u64>,
    pub first_mismatch: Option<String>,
    /// C and D: matches that covered every register and frame byte of a
    /// crossing exit.
    #[serde(default)]
    pub exits_matched: u64,
    /// C and D: crossing exits answered natively.
    #[serde(default)]
    pub answered: u64,
}

/// Queries of the general MOPP ray (entry I) the native walk was compared
/// on. The guest's result is the answer in every case.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RayParity {
    /// Every interpreter call (and every key, where seen) matched.
    pub matched: u64,
    pub mismatched: u64,
    /// Queries not compared to the end, by reason (the bail names of
    /// [`EntryStats::bails`]).
    pub unverified: BTreeMap<String, u64>,
    /// Queries whose fraction moved at a terminal the arm could not see.
    pub fraction_moved: u64,
    /// The first mismatch: the observation and both sides.
    pub first_mismatch: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EntryStats {
    /// Entry name. Vector and instance trace rows count only float environments.
    pub name: String,
    /// The guest entry, 8 hex digits.
    pub addr: String,
    /// Calls the native kernel answered.
    pub native: u64,
    /// Calls left to the lifted code, by reason (`env`, `float`, `fault`,
    /// `data`, `depth`, `alias`, `trap`, `budget`, `grow`).
    pub bails: BTreeMap<String, u64>,
    /// Complete guest control words at entry, as zero-padded lowercase
    /// hexadecimal keys. Absent keys have count zero.
    #[serde(default)]
    pub mxcsr: BTreeMap<String, u64>,
    #[serde(default)]
    pub x87_control: BTreeMap<String, u64>,
}

/// Calls seen with each x87 precision control.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Precision {
    pub single: u64,
    pub reserved: u64,
    pub double: u64,
    pub extended: u64,
}
