//! The AI's counters: relaxed atomics, always on, read by the agent API (`world.ai`'s
//! `path_search` and `path_state`, docs/extensions/agent/agent-api-world.md).
//!
//! The route search's block ([`crate::path::block::Search`]) holds as many nodes and open-list slots
//! as the store's [`crate::Limits`] give it (`path_nodes`, `path_open`). [`path_search`] says how many
//! searches ran, how many filled the block or the open list at the limits they ran with, and how
//! many went past retail's 64 of either, which only a search at raised limits can. [`path_state`] counts the sector-graph search over the path state ([`crate::path::state`]) the same way.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::path::block::Search;

static SEARCHES: AtomicU64 = AtomicU64::new(0);
static FULL_NODES: AtomicU64 = AtomicU64::new(0);
static FULL_OPEN: AtomicU64 = AtomicU64::new(0);
static PAST_RETAIL_NODES: AtomicU64 = AtomicU64::new(0);
static PAST_RETAIL_OPEN: AtomicU64 = AtomicU64::new(0);

/// The route search's counts since the process started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathSearch {
    /// Searches run (`2c4030`, [`Search::run`]): one per try of a segment.
    pub searches: u64,
    /// Searches in which the block was full and refused a node.
    pub full_nodes: u64,
    /// Searches in which the open list was full and dropped a node.
    pub full_open: u64,
    /// Searches that made more nodes than retail's block holds.
    pub past_retail_nodes: u64,
    /// Searches whose open list held more nodes at once than retail's does.
    pub past_retail_open: u64,
}

/// The route search's counts since the process started.
pub fn path_search() -> PathSearch {
    PathSearch {
        searches: SEARCHES.load(Relaxed),
        full_nodes: FULL_NODES.load(Relaxed),
        full_open: FULL_OPEN.load(Relaxed),
        past_retail_nodes: PAST_RETAIL_NODES.load(Relaxed),
        past_retail_open: PAST_RETAIL_OPEN.load(Relaxed),
    }
}

/// Counts one finished search.
pub(crate) fn note_search(s: &Search) {
    let retail = crate::Limits::RETAIL;
    SEARCHES.fetch_add(1, Relaxed);
    if s.full_nodes {
        FULL_NODES.fetch_add(1, Relaxed);
    }
    if s.full_open {
        FULL_OPEN.fetch_add(1, Relaxed);
    }
    if s.nodes.nodes.len() > retail.path_nodes {
        PAST_RETAIL_NODES.fetch_add(1, Relaxed);
    }
    if s.peak_open > retail.path_open {
        PAST_RETAIL_OPEN.fetch_add(1, Relaxed);
    }
}

static STATE_SEARCHES: AtomicU64 = AtomicU64::new(0);
static STATE_FULL_RECORDS: AtomicU64 = AtomicU64::new(0);
static STATE_FULL_OPEN: AtomicU64 = AtomicU64::new(0);
static STATE_COST_DROPS: AtomicU64 = AtomicU64::new(0);
static STATE_PAST_RETAIL_RECORDS: AtomicU64 = AtomicU64::new(0);
static STATE_PAST_RETAIL_COST: AtomicU64 = AtomicU64::new(0);

/// The sector-graph search's counts since the process started (`2715a0`, `271630`, [`crate::path::state`]): the
/// path state's records and the cost bound are the store's `path_records` and `path_cost`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathState {
    /// Searches run (`2715a0`).
    pub searches: u64,
    /// Records refused because the state held `path_records`.
    pub full_records: u64,
    /// Open-list pushes dropped because the list held `path_records` slots.
    pub full_open: u64,
    /// Records (or first records) dropped because their cost reached `path_cost`.
    pub cost_drops: u64,
    /// Searches that made more records than retail's `0x400`.
    pub past_retail_records: u64,
    /// Records kept at a cost of `0x7fff` or more, which retail would have dropped.
    pub past_retail_cost: u64,
}

/// The sector-graph search's counts since the process started.
pub fn path_state() -> PathState {
    PathState {
        searches: STATE_SEARCHES.load(Relaxed),
        full_records: STATE_FULL_RECORDS.load(Relaxed),
        full_open: STATE_FULL_OPEN.load(Relaxed),
        cost_drops: STATE_COST_DROPS.load(Relaxed),
        past_retail_records: STATE_PAST_RETAIL_RECORDS.load(Relaxed),
        past_retail_cost: STATE_PAST_RETAIL_COST.load(Relaxed),
    }
}

/// Counts one finished `2715a0` that made `records` records.
pub(crate) fn note_state_search(records: u32) {
    STATE_SEARCHES.fetch_add(1, Relaxed);
    if records as usize > crate::path::state::RETAIL_RECORDS {
        STATE_PAST_RETAIL_RECORDS.fetch_add(1, Relaxed);
    }
}

pub(crate) fn note_full_records() {
    STATE_FULL_RECORDS.fetch_add(1, Relaxed);
}

pub(crate) fn note_full_open() {
    STATE_FULL_OPEN.fetch_add(1, Relaxed);
}

pub(crate) fn note_cost_drop() {
    STATE_COST_DROPS.fetch_add(1, Relaxed);
}

pub(crate) fn note_past_retail_cost() {
    STATE_PAST_RETAIL_COST.fetch_add(1, Relaxed);
}
