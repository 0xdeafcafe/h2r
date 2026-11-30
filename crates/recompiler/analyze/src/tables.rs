//! Edges the direct call graph misses, for `h2 graph` (docs/apps/cli/graph.md,
//! "Edges the code does not make").
//!
//! | Source | Edge kind | Rule |
//! |---|---|---|
//! | A function reads a table of code pointers (an object type's definition, a vtable, a handler table) | `address_taken` | the reader gets an edge to every function the table stores |
//! | `call [r + off]` or `call [table + i*4]` where `r` holds a table address loaded from a constant | `indirect` | the slot's stored function ([`resolve`]) |
//! | A port's feature declares a guest callee (`calls_guest*`) | `declared` | each Rust port of the feature gets an edge to the callee ([`declared_edges`]) |
//!
//! A table is a run of stored code words (`prune::Graph::stored_at`) whose
//! neighbours lie within [`MAX_GAP`] bytes ([`tables`]): an array of structs
//! with a function pointer in each is one table. A function reads a table
//! when it holds a data address inside it or up to [`SLACK`] bytes before it
//! (the base of an array, a header word). A table nobody reads is an
//! orphan: its functions keep no caller.

use std::collections::{BTreeMap, BTreeSet};

use crate::access::CallVia;

/// The most bytes between two stored code words of one table.
pub const MAX_GAP: u32 = 0x40;
/// The most bytes one table spans.
pub const MAX_EXTENT: u32 = 0x2000;
/// How far before a table's first word a held address still names it.
pub const SLACK: u32 = 0x20;
/// The most words [`resolve`] reads from a `call [table + i*4]`.
pub const MAX_RUN: u32 = 256;

/// A table of code pointers: `[start, end)` with the stored words in it, as
/// (location, function entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub start: u32,
    pub end: u32,
    pub slots: Vec<(u32, u32)>,
}

/// The tables `stored_at` (location to function entry) forms, by address.
pub fn tables(stored_at: &BTreeMap<u32, u32>) -> Vec<Table> {
    let mut out: Vec<Table> = Vec::new();
    for (&at, &to) in stored_at {
        if let Some(t) = out.last_mut()
            && at.wrapping_sub(t.end) <= MAX_GAP
            && at + 4 - t.start <= MAX_EXTENT
        {
            t.end = at + 4;
            t.slots.push((at, to));
            continue;
        }
        out.push(Table { start: at, end: at + 4, slots: vec![(at, to)] });
    }
    out
}

/// What [`address_taken`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Taken {
    /// (reader, function the reader's table stores).
    pub edges: BTreeSet<(u32, u32)>,
    /// Tables no function reads.
    pub orphans: Vec<Table>,
}

/// The `address_taken` edges: each function in `held` (function entry to the
/// data addresses its instructions hold) to the functions of every table it
/// reads.
pub fn address_taken(stored_at: &BTreeMap<u32, u32>, held: &BTreeMap<u32, BTreeSet<u32>>) -> Taken {
    let ts = tables(stored_at);
    let mut read = vec![false; ts.len()];
    let mut out = Taken::default();
    for (&from, addrs) in held {
        for &a in addrs {
            // The first table that ends after `a`, then any whose slack covers it.
            let mut i = ts.partition_point(|t| t.end <= a);
            while i < ts.len() && ts[i].start.saturating_sub(SLACK) <= a {
                read[i] = true;
                for &(_, to) in &ts[i].slots {
                    if to != from {
                        out.edges.insert((from, to));
                    }
                }
                i += 1;
            }
        }
    }
    out.orphans = ts.into_iter().zip(read).filter(|(_, r)| !r).map(|(t, _)| t).collect();
    out
}

/// How far before a table's first word a pointer to a struct that holds the
/// table (an object type's definition) still names it.
pub const POINTER_SLACK: u32 = 0x100;
/// The most words one array of pointers spans.
pub const MAX_POINTER_RUN: u32 = 0x400;

/// The second hop of `address_taken`: a function holds the address of an
/// array of data pointers (`words`, location to value: an object type
/// registry, a static object's vtable pointer) and each pointer names a table
/// of code pointers, up to [`POINTER_SLACK`] bytes before its first word. The
/// reader gets an edge to every function of every table the array leads to.
/// This is what gives a function the type definitions' update slots
/// (`BIPED_UPDATE` is stored in the `bipd` definition, which the registry
/// points at).
pub fn pointer_taken(stored_at: &BTreeMap<u32, u32>, words: &BTreeMap<u32, u32>, held: &BTreeMap<u32, BTreeSet<u32>>) -> BTreeSet<(u32, u32)> {
    let ts = tables(stored_at);
    // Runs of pointer words that name a table: (start, end, tables).
    let mut runs: Vec<(u32, u32, BTreeSet<usize>)> = Vec::new();
    for (&loc, &v) in words {
        let i = ts.partition_point(|t| t.end <= v);
        if i >= ts.len() || ts[i].start.saturating_sub(POINTER_SLACK) > v {
            continue;
        }
        if let Some(r) = runs.last_mut()
            && loc.wrapping_sub(r.1) <= MAX_GAP
            && loc + 4 - r.0 <= MAX_POINTER_RUN * 4
        {
            r.1 = loc + 4;
            r.2.insert(i);
            continue;
        }
        runs.push((loc, loc + 4, BTreeSet::from([i])));
    }
    let mut out = BTreeSet::new();
    for (&from, addrs) in held {
        for &a in addrs {
            let mut i = runs.partition_point(|r| r.1 <= a);
            while i < runs.len() && runs[i].0.saturating_sub(SLACK) <= a {
                for &t in &runs[i].2 {
                    for &(_, to) in &ts[t].slots {
                        if to != from {
                            out.insert((from, to));
                        }
                    }
                }
                i += 1;
            }
        }
    }
    out
}

/// The functions an indirect call reads from the image's own data: the word a
/// `call [var]` names, or the words of the table a `call [table + i*4]`
/// indexes. Nothing for the calls that name a pointer global's pointee.
pub fn resolve(stored_at: &BTreeMap<u32, u32>, via: CallVia) -> Vec<u32> {
    match via {
        CallVia::Variable(a) => stored_at.get(&a).copied().into_iter().collect(),
        CallVia::Table(a) => {
            let mut out = Vec::new();
            let mut misses = 0;
            for i in 0..MAX_RUN {
                match stored_at.get(&a.wrapping_add(4 * i)) {
                    Some(&to) => {
                        misses = 0;
                        if !out.contains(&to) {
                            out.push(to);
                        }
                    }
                    None => {
                        misses += 1;
                        if misses >= 8 {
                            break;
                        }
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// (port, callee) for each feature's declared guest callee and each Rust port
/// of the same feature. `ports` is entry to feature; `calls` is (feature,
/// callee).
pub fn declared_edges(ports: &BTreeMap<u32, String>, calls: &[(String, u32)]) -> BTreeSet<(u32, u32)> {
    let mut by_feature: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for (&port, feature) in ports {
        by_feature.entry(feature).or_default().push(port);
    }
    let mut out = BTreeSet::new();
    for (feature, callee) in calls {
        for &port in by_feature.get(feature.as_str()).into_iter().flatten() {
            if port != *callee {
                out.insert((port, *callee));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: u32 = 0x20000;

    fn stored(words: &[(u32, u32)]) -> BTreeMap<u32, u32> {
        words.iter().copied().collect()
    }

    #[test]
    fn stored_words_close_together_form_one_table() {
        // Two struct rows 0x30 apart, then a word far away.
        let s = stored(&[(DATA + 0x10, 0x1000), (DATA + 0x40, 0x2000), (DATA + 0x400, 0x3000)]);
        let t = tables(&s);
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].start, t[0].end, t[0].slots.len()), (DATA + 0x10, DATA + 0x44, 2));
        assert_eq!(t[1].slots, [(DATA + 0x400, 0x3000)]);
    }

    #[test]
    fn a_table_is_cut_at_its_extent() {
        let words: Vec<(u32, u32)> = (0..0x1000).map(|i| (DATA + 0x30 * i, 0x1000 + 4 * i)).collect();
        let t = tables(&stored(&words));
        assert!(t.len() > 1);
        assert!(t.iter().all(|t| t.end - t.start <= MAX_EXTENT));
    }

    #[test]
    fn a_reader_of_the_array_base_gets_every_function_the_array_stores() {
        // An object type table: a function pointer in each 0x30-byte row.
        let s = stored(&[(DATA + 0x8, 0xdd360), (DATA + 0x38, 0xdd990), (DATA + 0x68, 0xe24f0)]);
        // The reader holds the array's base, 8 bytes before the first word.
        let held = BTreeMap::from([(0x5000, BTreeSet::from([DATA])), (0x6000, BTreeSet::from([0x30000]))]);
        let t = address_taken(&s, &held);
        assert_eq!(t.edges, BTreeSet::from([(0x5000, 0xdd360), (0x5000, 0xdd990), (0x5000, 0xe24f0)]));
        assert!(t.orphans.is_empty());
    }

    #[test]
    fn a_reader_of_a_pointer_array_gets_the_functions_of_the_tables_it_names() {
        // Two definitions (a struct before each table's first word), and an
        // array of two pointers to them; one reader holds the array.
        let s = stored(&[(DATA + 0x40, 0xdd360), (DATA + 0x44, 0xdd990), (DATA + 0x400, 0xefde0)]);
        let words = BTreeMap::from([(DATA + 0x900, DATA), (DATA + 0x904, DATA + 0x3c0), (DATA + 0x908, DATA + 0x5000)]);
        let held = BTreeMap::from([(0x5000, BTreeSet::from([DATA + 0x900])), (0x6000, BTreeSet::from([DATA + 0x1000]))]);
        let e = pointer_taken(&s, &words, &held);
        assert_eq!(e, BTreeSet::from([(0x5000, 0xdd360), (0x5000, 0xdd990), (0x5000, 0xefde0)]));
    }

    #[test]
    fn a_table_nobody_reads_is_an_orphan_and_makes_no_edge() {
        let s = stored(&[(DATA, 0x1000), (DATA + 0x1000, 0x2000)]);
        let held = BTreeMap::from([(0x5000, BTreeSet::from([DATA + 0x1000]))]);
        let t = address_taken(&s, &held);
        assert_eq!(t.edges, BTreeSet::from([(0x5000, 0x2000)]));
        assert_eq!(t.orphans.len(), 1);
        assert_eq!(t.orphans[0].slots, [(DATA, 0x1000)]);
    }

    #[test]
    fn a_function_does_not_get_an_edge_to_itself() {
        let s = stored(&[(DATA, 0x5000)]);
        let held = BTreeMap::from([(0x5000, BTreeSet::from([DATA]))]);
        assert!(address_taken(&s, &held).edges.is_empty());
    }

    #[test]
    fn a_called_variable_and_a_table_index_resolve_to_the_stored_functions() {
        let s = stored(&[(DATA, 0x1000), (DATA + 4, 0x2000), (DATA + 12, 0x3000), (DATA + 0x400, 0x4000)]);
        assert_eq!(resolve(&s, CallVia::Variable(DATA + 4)), [0x2000]);
        assert!(resolve(&s, CallVia::Variable(DATA + 8)).is_empty());
        // One empty slot inside the table does not end it; a long hole does.
        assert_eq!(resolve(&s, CallVia::Table(DATA)), [0x1000, 0x2000, 0x3000]);
        assert!(resolve(&s, CallVia::Unresolved).is_empty());
        assert!(resolve(&s, CallVia::Vtable { global: DATA, slot: 0 }).is_empty());
    }

    #[test]
    fn a_features_callees_belong_to_its_ports() {
        let ports = BTreeMap::from([(0xdd360, "sim_objects".to_owned()), (0xdd990, "sim_objects".to_owned()), (0x9000, "hud".to_owned())]);
        let calls = [("sim_objects".to_owned(), 0xe24f0), ("sim_objects".to_owned(), 0xdd360), ("none".to_owned(), 0x1)];
        let e = declared_edges(&ports, &calls);
        assert_eq!(e, BTreeSet::from([(0xdd360, 0xe24f0), (0xdd990, 0xe24f0), (0xdd990, 0xdd360)]));
    }
}
