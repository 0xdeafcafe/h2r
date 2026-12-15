//! The AI's counters: relaxed atomics, always on, read by the agent API (`world.ai`'s
//! `path_search`, docs/extensions/agent/agent-api-world.md).
//!
//! The route search's block ([`crate::path::block::Search`]) holds as many nodes and open-list slots
//! as the store's [`crate::Limits`] give it (`path_nodes`, `path_open`). [`path_search`] says how many
//! searches ran, how many filled the block or the open list at the limits they ran with, and how
//! many went past retail's 64 of either, which only a search at raised limits can.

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
