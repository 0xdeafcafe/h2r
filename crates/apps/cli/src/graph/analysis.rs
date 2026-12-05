//! Structure of the graph: `dead`, `clusters`, `core` and `cut`
//! (docs/apps/cli/graph.md, "Structure"). Pure functions over a [`Model`]; the
//! per-function results (cluster, k-core, betweenness) are written back to the
//! database's `analysis` table by the command.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::model::{Metrics, Model, Side};
use super::query::{Adj, Report, TICK, boundary, parse_set};

/// The weight of one direct call edge (`call`, `tail`, `branch`, `switch`)
/// to a function with at most [`FAN_IN_FREE`] callers.
pub const CALL_WEIGHT: f64 = 1.0;
/// A callee with more distinct callers than this is a utility, not part of
/// any one system: each of its direct edges weighs `1 / (1 + ln(callers /
/// this))`.
pub const FAN_IN_FREE: f64 = 32.0;
/// The weight of an edge by kind. Everything but a direct call weighs much
/// less, and is divided by `sqrt(fan-out)` of its source within the kind: a
/// table reader or a feature with 200 callees ties to each very weakly
/// (`declared`, `address_taken` and `vtable` fan out per feature, per table).
pub fn kind_weight(kind: &str) -> f64 {
    match kind {
        "call" | "tail" | "branch" | "switch" => CALL_WEIGHT,
        "ref" => 0.5,
        "indirect" => 0.3,
        "vtable" => 0.1,
        "declared" => 0.1,
        "address_taken" => 0.05,
        _ => 0.1,
    }
}
/// The resolution the first Louvain pass runs at (1 is plain modularity;
/// higher gives smaller communities).
pub const DEFAULT_RESOLUTION: f64 = 1.0;
/// A cluster over this many functions is split again, at a higher
/// resolution, until none is or it will not split.
pub const DEFAULT_MAX_SIZE: usize = 300;
/// The most a shared global region ties one function to the region (a region
/// touched by `k` functions ties each with `min(this, 1/sqrt(k))`, and a
/// writer 1.5 times that): weaker than a call, and weaker the more functions
/// share it.
pub const REGION_WEIGHT: f64 = 0.5;

fn fn_json(m: &Model, a: u32) -> Value {
    match m.funcs.get(&a) {
        Some(f) => json!({"addr": a, "name": f.name, "side": f.side.name(), "bytes": f.bytes}),
        None => json!({"addr": a}),
    }
}

// ---------------------------------------------------------------------------
// dead
// ---------------------------------------------------------------------------

/// The roots `dead` walks from: the game tick, the image entry, every
/// function whose address is taken (found in data or held by code, or the
/// target of a `ref`, `vtable` or `address_taken` edge: thread entries,
/// callbacks, handler tables), every Rust port, and `extra`.
pub fn roots(m: &Model, extra: &[u32]) -> BTreeSet<u32> {
    let mut r: BTreeSet<u32> = extra.iter().copied().filter(|a| m.funcs.contains_key(a)).collect();
    if m.funcs.contains_key(&TICK) {
        r.insert(TICK);
    }
    for f in m.funcs.values() {
        if f.side == Side::Rust || matches!(f.source.as_str(), "Entry" | "CodeRef" | "DataPointer") {
            r.insert(f.addr);
        }
    }
    for e in &m.edges {
        if matches!(e.kind.as_str(), "ref" | "vtable" | "address_taken") && m.funcs.contains_key(&e.to) {
            r.insert(e.to);
        }
    }
    r
}

/// Functions no root reaches over any edge, largest first.
pub fn dead(m: &Model, extra: &[u32], top: usize) -> Report {
    let adj = Adj::new(m, false);
    let roots = roots(m, extra);
    let mut seen: BTreeSet<u32> = roots.clone();
    let mut q: VecDeque<u32> = roots.iter().copied().collect();
    while let Some(a) = q.pop_front() {
        for e in adj.out.get(&a).into_iter().flatten() {
            if seen.insert(e.to) {
                q.push_back(e.to);
            }
        }
    }
    let mut dead: Vec<u32> = m.funcs.keys().copied().filter(|a| !seen.contains(a)).collect();
    dead.sort_by(|a, b| m.funcs[b].bytes.cmp(&m.funcs[a].bytes).then(a.cmp(b)));
    let bytes: u64 = dead.iter().map(|a| u64::from(m.funcs[a].bytes)).sum();
    let mut by_side: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for a in &dead {
        let f = &m.funcs[a];
        let e = by_side.entry(f.side.name()).or_default();
        e.0 += 1;
        e.1 += u64::from(f.bytes);
    }
    let mut text = format!("dead: {} of {} functions ({bytes} bytes) reachable from none of {} roots\n", dead.len(), m.funcs.len(), roots.len());
    for (side, (n, b)) in &by_side {
        let _ = writeln!(text, "  {side}: {n} functions, {b} bytes");
    }
    let _ = writeln!(text, "{:>7}  function", "bytes");
    for a in dead.iter().take(top) {
        let _ = writeln!(text, "{:>7}  {}", m.funcs[a].bytes, m.fn_label(*a));
    }
    let js: Vec<Value> = dead.iter().map(|a| fn_json(m, *a)).collect();
    let sides: BTreeMap<&str, Value> = by_side.iter().map(|(s, (n, b))| (*s, json!({"functions": n, "bytes": b}))).collect();
    Report {
        text,
        json: json!({"roots": roots.len(), "functions": m.funcs.len(), "dead_functions": dead.len(), "dead_bytes": bytes, "by_side": sides, "dead": js}),
    }
}

// ---------------------------------------------------------------------------
// clusters
// ---------------------------------------------------------------------------

type Wadj = Vec<Vec<(usize, f64)>>;

fn wadj(n: usize, edges: &[(usize, usize, f64)]) -> Wadj {
    let mut adj: Wadj = vec![Vec::new(); n];
    for &(a, b, w) in edges {
        if a == b {
            adj[a].push((a, w));
        } else {
            adj[a].push((b, w));
            adj[b].push((a, w));
        }
    }
    adj
}

fn degree(adj: &Wadj, i: usize) -> f64 {
    adj[i].iter().map(|&(j, w)| if j == i { 2.0 * w } else { w }).sum()
}

/// One Louvain level: nodes move to the neighbouring community with the best
/// modularity gain until none moves. Returns the community of each node
/// (compact, from 0) and the count.
fn level(adj: &Wadj, gamma: f64) -> (Vec<usize>, usize) {
    let n = adj.len();
    let k: Vec<f64> = (0..n).map(|i| degree(adj, i)).collect();
    let m2: f64 = k.iter().sum();
    let mut comm: Vec<usize> = (0..n).collect();
    let mut tot = k.clone();
    if m2 > 0.0 {
        for _ in 0..50 {
            let mut moved = false;
            for i in 0..n {
                let mut wc: BTreeMap<usize, f64> = BTreeMap::new();
                for &(j, w) in &adj[i] {
                    if j != i {
                        *wc.entry(comm[j]).or_insert(0.0) += w;
                    }
                }
                let ci = comm[i];
                tot[ci] -= k[i];
                let gain = |c: usize, wc: &BTreeMap<usize, f64>, tot: &[f64]| wc.get(&c).copied().unwrap_or(0.0) - gamma * tot[c] * k[i] / m2;
                let mut best = ci;
                let mut best_gain = gain(ci, &wc, &tot[..]);
                for &c in wc.keys() {
                    let g = gain(c, &wc, &tot[..]);
                    if g > best_gain + 1e-12 {
                        best = c;
                        best_gain = g;
                    }
                }
                tot[best] += k[i];
                if best != ci {
                    comm[i] = best;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
    }
    let mut ids: BTreeMap<usize, usize> = BTreeMap::new();
    for c in &mut comm {
        let next = ids.len();
        *c = *ids.entry(*c).or_insert(next);
    }
    let count = ids.len();
    (comm, count)
}

fn aggregate(adj: &Wadj, comm: &[usize], count: usize) -> Wadj {
    let mut w: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (i, row) in adj.iter().enumerate() {
        for &(j, x) in row {
            if j < i {
                continue;
            }
            // Each pair is listed from both ends: take it once, from the lower.
            let (a, b) = (comm[i].min(comm[j]), comm[i].max(comm[j]));
            *w.entry((a, b)).or_insert(0.0) += x;
        }
    }
    let edges: Vec<(usize, usize, f64)> = w.into_iter().map(|((a, b), x)| (a, b, x)).collect();
    wadj(count, &edges)
}

/// Louvain community detection over `n` nodes and weighted undirected
/// `edges`: the community of each node, numbered from 0 by first appearance.
/// Deterministic: nodes are visited in index order and ties keep the node
/// where it is.
#[cfg(test)]
pub fn louvain(n: usize, edges: &[(usize, usize, f64)]) -> Vec<usize> {
    louvain_at(n, edges, 1.0)
}

/// [`louvain`] at resolution `gamma`: the modularity gain's expected-weight
/// term is scaled by it, so a higher value gives smaller communities.
pub fn louvain_at(n: usize, edges: &[(usize, usize, f64)], gamma: f64) -> Vec<usize> {
    let mut member: Vec<usize> = (0..n).collect();
    let mut adj = wadj(n, edges);
    loop {
        let nodes = adj.len();
        let (comm, count) = level(&adj, gamma);
        if count == nodes {
            break;
        }
        for m in &mut member {
            *m = comm[*m];
        }
        adj = aggregate(&adj, &comm, count);
    }
    let mut ids: BTreeMap<usize, usize> = BTreeMap::new();
    member
        .into_iter()
        .map(|c| {
            let next = ids.len();
            *ids.entry(c).or_insert(next)
        })
        .collect()
}

/// The modularity of `member` over `edges`.
#[cfg(test)]
pub fn modularity(n: usize, edges: &[(usize, usize, f64)], member: &[usize]) -> f64 {
    let adj = wadj(n, edges);
    let k: Vec<f64> = (0..n).map(|i| degree(&adj, i)).collect();
    let m2: f64 = k.iter().sum();
    if m2 == 0.0 {
        return 0.0;
    }
    let mut inside = 0.0;
    for &(a, b, w) in edges {
        if member[a] == member[b] {
            inside += 2.0 * w;
        }
    }
    let mut tot: BTreeMap<usize, f64> = BTreeMap::new();
    for i in 0..n {
        *tot.entry(member[i]).or_insert(0.0) += k[i];
    }
    inside / m2 - tot.values().map(|t| (t / m2) * (t / m2)).sum::<f64>()
}

/// The region a data access touches, as (through a pointer, region address).
fn region_key(m: &Model, ptr: bool, base: u32) -> (bool, u32) {
    (ptr, if ptr { base } else { m.region_at(base).map_or(base, |r| r.addr) })
}

/// The graph Louvain runs on: a node per function (library code left out),
/// then one per shared region; the edges between functions, weighted by kind
/// ([`kind_weight`]), and each region tied to the functions touching it.
/// Returns the function addresses (node `i` is `addrs[i]`), the node count and
/// the edges.
pub fn cluster_graph(m: &Model) -> (Vec<u32>, usize, Vec<(usize, usize, f64)>) {
    let addrs: Vec<u32> = m.funcs.values().filter(|f| !f.library).map(|f| f.addr).collect();
    let idx: BTreeMap<u32, usize> = addrs.iter().enumerate().map(|(i, &a)| (a, i)).collect();
    let direct = |k: &str| matches!(k, "call" | "tail" | "branch" | "switch");
    // Distinct callers of each function by direct edges, and each source's
    // fan-out within a kind.
    let mut callers: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut fan: BTreeMap<(usize, &str), BTreeSet<usize>> = BTreeMap::new();
    for e in &m.edges {
        if let (Some(&a), Some(&b)) = (idx.get(&e.from), idx.get(&e.to))
            && a != b
        {
            if direct(&e.kind) {
                callers.entry(b).or_default().insert(a);
            } else {
                fan.entry((a, e.kind.as_str())).or_default().insert(b);
            }
        }
    }
    // The weight of a directed pair is the strongest of its edges.
    let mut pair: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for e in &m.edges {
        let (Some(&a), Some(&b)) = (idx.get(&e.from), idx.get(&e.to)) else { continue };
        if a == b {
            continue;
        }
        let w = if direct(&e.kind) {
            let c = callers.get(&b).map_or(1, BTreeSet::len) as f64;
            kind_weight(&e.kind) / (1.0 + (c / FAN_IN_FREE).ln().max(0.0))
        } else {
            let f = fan.get(&(a, e.kind.as_str())).map_or(1, BTreeSet::len) as f64;
            kind_weight(&e.kind) / f.sqrt().max(1.0)
        };
        let slot = pair.entry((a, b)).or_insert(0.0);
        *slot = slot.max(w);
    }
    let mut weights: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for ((a, b), w) in pair {
        *weights.entry((a.min(b), a.max(b))).or_insert(0.0) += w;
    }
    let mut touch: BTreeMap<(bool, u32), BTreeMap<usize, bool>> = BTreeMap::new();
    for a in &m.accesses {
        let Some(&f) = idx.get(&a.func) else { continue };
        let w = touch.entry(region_key(m, a.ptr, a.base)).or_default().entry(f).or_insert(false);
        *w |= a.write;
    }
    let mut n = addrs.len();
    let mut edges: Vec<(usize, usize, f64)> = weights.into_iter().map(|((a, b), w)| (a, b, w)).collect();
    for users in touch.values() {
        if users.len() < 2 {
            continue;
        }
        let base = REGION_WEIGHT.min(1.0 / (users.len() as f64).sqrt());
        let node = n;
        n += 1;
        for (&f, &write) in users {
            edges.push((f, node, if write { base * 1.5 } else { base }));
        }
    }
    (addrs, n, edges)
}

/// How `clusters` cuts the graph.
#[derive(Debug, Clone, Copy)]
pub struct ClusterOptions {
    /// The first pass's Louvain resolution ([`DEFAULT_RESOLUTION`]).
    pub resolution: f64,
    /// A cluster larger than this is split again ([`DEFAULT_MAX_SIZE`]).
    pub max_size: usize,
}

impl Default for ClusterOptions {
    fn default() -> Self {
        ClusterOptions { resolution: DEFAULT_RESOLUTION, max_size: DEFAULT_MAX_SIZE }
    }
}

/// The most times a split doubles the resolution looking for a cut.
const MAX_DOUBLINGS: usize = 6;

/// Splits `group` (function nodes, all below `nf`) until no part has more
/// than `max` functions: Louvain on the group's subgraph (with the regions
/// its functions touch, each tied only to the group), at a resolution doubled
/// until it gives at least two parts or [`MAX_DOUBLINGS`] is spent.
fn split(group: &[usize], nf: usize, edges: &[(usize, usize, f64)], incident: &[Vec<usize>], gamma: f64, max: usize, out: &mut Vec<Vec<usize>>) {
    if group.len() <= max {
        out.push(group.to_vec());
        return;
    }
    let mut local: BTreeMap<usize, usize> = group.iter().enumerate().map(|(i, &g)| (g, i)).collect();
    let mut sub: Vec<(usize, usize, f64)> = Vec::new();
    let mut done: BTreeSet<usize> = BTreeSet::new();
    for &g in group {
        for &ei in &incident[g] {
            if !done.insert(ei) {
                continue;
            }
            let (a, b, w) = edges[ei];
            let a_in = a < nf && local.contains_key(&a);
            let b_in = b < nf && local.contains_key(&b);
            if a_in && b_in {
                sub.push((local[&a], local[&b], w));
            } else if a_in || b_in {
                // The other end is a region node (functions outside the
                // group are not part of the subgraph): tie it to the group.
                let (member, other) = if a_in { (a, b) } else { (b, a) };
                if other >= nf {
                    let next = local.len();
                    let r = *local.entry(other).or_insert(next);
                    sub.push((local[&member], r, w));
                }
            }
        }
    }
    let mut g = gamma;
    for _ in 0..=MAX_DOUBLINGS {
        g *= 2.0;
        let member = louvain_at(local.len(), &sub, g);
        let mut parts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, &node) in group.iter().enumerate() {
            parts.entry(member[i]).or_default().push(node);
        }
        if parts.len() >= 2 {
            for p in parts.into_values() {
                split(&p, nf, edges, incident, g, max, out);
            }
            return;
        }
    }
    out.push(group.to_vec());
}

/// Cluster ids for every function but library code: Louvain over
/// [`cluster_graph`], numbered from 1 with the largest cluster first (ties by
/// lowest address).
pub fn cluster_ids(m: &Model) -> BTreeMap<u32, u32> {
    cluster_ids_with(m, ClusterOptions::default())
}

/// [`cluster_ids`] with the resolution and size limit given.
pub fn cluster_ids_with(m: &Model, o: ClusterOptions) -> BTreeMap<u32, u32> {
    let (addrs, n, edges) = cluster_graph(m);
    let member = louvain_at(n, &edges, o.resolution);
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..addrs.len() {
        groups.entry(member[i]).or_default().push(i);
    }
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, &(a, b, _)) in edges.iter().enumerate() {
        incident[a].push(i);
        incident[b].push(i);
    }
    let mut parts: Vec<Vec<usize>> = Vec::new();
    for g in groups.into_values() {
        split(&g, addrs.len(), &edges, &incident, o.resolution, o.max_size.max(2), &mut parts);
    }
    let mut order: Vec<Vec<u32>> = parts.into_iter().map(|p| p.into_iter().map(|i| addrs[i]).collect()).collect();
    for g in &mut order {
        g.sort_unstable();
    }
    order.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    let mut out = BTreeMap::new();
    for (i, g) in order.iter().enumerate() {
        for &a in g {
            out.insert(a, i as u32 + 1);
        }
    }
    out
}

/// Words too common in names to say what a cluster is.
const GENERIC: &[&str] = &[
    "sub", "fun", "func", "proc", "the", "and", "for", "update", "init", "new", "get", "set", "sim", "native", "bridge", "hook", "typed", "implement",
    "dispose", "free", "alloc", "data", "global", "feature",
];

fn words(name: &str) -> BTreeSet<String> {
    name.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3 && !t.chars().all(|c| c.is_ascii_digit()) && !t.starts_with("0x") && !GENERIC.contains(t))
        .map(str::to_owned)
        .collect()
}

/// The words a function says about itself: its name and the features and
/// points that own it.
fn function_words(m: &Model, owners: &BTreeMap<u32, BTreeSet<&str>>, a: u32) -> BTreeSet<String> {
    let mut w = words(&m.funcs[&a].name);
    for t in owners.get(&a).into_iter().flatten() {
        w.extend(words(t));
    }
    w
}

fn owner_texts(m: &Model) -> BTreeMap<u32, BTreeSet<&str>> {
    let mut by: BTreeMap<u32, BTreeSet<&str>> = BTreeMap::new();
    for o in &m.owners {
        for t in [o.feature.as_str(), o.point.as_str()] {
            if !t.is_empty() {
                by.entry(o.addr).or_default().insert(t);
            }
        }
    }
    by
}

/// A name for a cluster: the two words that set its functions' names and
/// owning features apart from the image's (count in the cluster, weighted by
/// how rare the word is overall), else the most-touched region with a name,
/// else the most-touched region, else `unnamed`.
pub fn guess_name(m: &Model, members: &[u32], top_regions: &[(String, usize)]) -> String {
    let owners = owner_texts(m);
    let mut overall: BTreeMap<String, usize> = BTreeMap::new();
    for &a in m.funcs.keys() {
        for w in function_words(m, &owners, a) {
            *overall.entry(w).or_insert(0) += 1;
        }
    }
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for a in members {
        for w in function_words(m, &owners, *a) {
            *count.entry(w).or_insert(0) += 1;
        }
    }
    let total = overall.values().sum::<usize>().max(1) as f64;
    let mut ranked: Vec<(String, f64)> = count
        .into_iter()
        .map(|(w, c)| {
            let g = overall.get(&w).copied().unwrap_or(c).max(1) as f64;
            let score = c as f64 * (1.0 + total / g).ln() * (c as f64 / g);
            (w, score)
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let picks: Vec<String> = ranked.into_iter().take(2).map(|(w, _)| w).collect();
    let named = |r: &&(String, usize)| !r.0.trim_start_matches('[').starts_with("0x");
    if !picks.is_empty() {
        picks.join("/")
    } else if let Some(r) = top_regions.iter().find(named) {
        format!("data {}", r.0.trim_start_matches('[').trim_end_matches(']'))
    } else if let Some(r) = top_regions.first() {
        format!("data {}", r.0)
    } else {
        "unnamed".to_owned()
    }
}

/// One cluster of the stored assignment.
pub struct Cluster {
    pub id: u32,
    pub members: Vec<u32>,
}

/// The stored clusters (`m.analysis`), largest first.
pub fn stored_clusters(m: &Model) -> Vec<Cluster> {
    let mut by: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&a, x) in &m.analysis {
        if x.cluster != 0 && m.funcs.contains_key(&a) {
            by.entry(x.cluster).or_default().push(a);
        }
    }
    let mut v: Vec<Cluster> = by.into_iter().map(|(id, members)| Cluster { id, members }).collect();
    v.sort_by(|a, b| b.members.len().cmp(&a.members.len()).then(a.id.cmp(&b.id)));
    v
}

/// The regions a set of functions touches, by how many of them touch each.
fn top_regions(m: &Model, by_func: &BTreeMap<u32, BTreeSet<(bool, u32)>>, members: &[u32], n: usize) -> Vec<(String, usize)> {
    let mut count: BTreeMap<(bool, u32), usize> = BTreeMap::new();
    for a in members {
        for k in by_func.get(a).into_iter().flatten() {
            *count.entry(*k).or_insert(0) += 1;
        }
    }
    let mut v: Vec<((bool, u32), usize)> = count.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter()
        .take(n)
        .map(|((ptr, base), c)| (if ptr { format!("[{}]", m.region_name(base)) } else { m.region_name(base) }, c))
        .collect()
}

fn touched_by_func(m: &Model) -> BTreeMap<u32, BTreeSet<(bool, u32)>> {
    let mut by: BTreeMap<u32, BTreeSet<(bool, u32)>> = BTreeMap::new();
    for a in &m.accesses {
        by.entry(a.func).or_default().insert(region_key(m, a.ptr, a.base));
    }
    by
}

/// The stored clusters of at least `min` functions: size, sides, the regions
/// they touch most and a guessed name.
pub fn clusters_report(m: &Model, min: usize, top: usize) -> Report {
    let all = stored_clusters(m);
    if all.is_empty() {
        return Report { text: "no clusters stored (run h2 graph clusters)\n".to_owned(), json: json!({"clusters": []}) };
    }
    let by_func = touched_by_func(m);
    let shown: Vec<&Cluster> = all.iter().filter(|c| c.members.len() >= min).collect();
    let singles = all.len() - all.iter().filter(|c| c.members.len() >= 2).count();
    let mut text = format!(
        "{} clusters over {} functions ({singles} singletons); {} of at least {min} functions\n",
        all.len(),
        m.analysis.len(),
        shown.len(),
    );
    let _ = writeln!(text, "{:>5} {:>6} {:>6} {:>5} {:>7}  name; regions", "id", "size", "lifted", "rust", "dropped");
    let mut js = Vec::new();
    for (rank, c) in shown.iter().enumerate() {
        let side = |s: Side| c.members.iter().filter(|a| m.funcs[*a].side == s).count();
        let regions = top_regions(m, &by_func, &c.members, 3);
        let name = guess_name(m, &c.members, &regions);
        if rank < top {
            let _ = writeln!(
                text,
                "{:>5} {:>6} {:>6} {:>5} {:>7}  {name}; {}",
                format!("c{}", c.id),
                c.members.len(),
                side(Side::Lifted),
                side(Side::Rust),
                side(Side::Dropped),
                regions.iter().map(|(r, n)| format!("{r} ({n})")).collect::<Vec<_>>().join(", ")
            );
        }
        js.push(json!({
            "id": c.id, "size": c.members.len(), "name": name,
            "lifted": side(Side::Lifted), "rust": side(Side::Rust), "dropped": side(Side::Dropped),
            "bytes": c.members.iter().map(|a| u64::from(m.funcs[a].bytes)).sum::<u64>(),
            "regions": regions.iter().map(|(r, n)| json!({"region": r, "functions": n})).collect::<Vec<_>>(),
            "members": c.members,
        }));
    }
    Report { text, json: json!({"clusters": js, "total": all.len(), "singletons": singles}) }
}

// ---------------------------------------------------------------------------
// core
// ---------------------------------------------------------------------------

/// The k-core number of each node of an undirected simple graph (`nbr[i]` is
/// node `i`'s neighbours, no self loops): the largest k for which the node
/// stays when every node of fewer than k neighbours is peeled away.
pub fn kcore(nbr: &[BTreeSet<usize>]) -> Vec<u32> {
    let n = nbr.len();
    let mut deg: Vec<usize> = nbr.iter().map(BTreeSet::len).collect();
    let mut queue: BTreeSet<(usize, usize)> = deg.iter().enumerate().map(|(i, &d)| (d, i)).collect();
    let mut core = vec![0u32; n];
    let mut removed = vec![false; n];
    let mut k = 0usize;
    while let Some(&(d, v)) = queue.iter().next() {
        queue.remove(&(d, v));
        k = k.max(d);
        core[v] = k as u32;
        removed[v] = true;
        for &u in &nbr[v] {
            if !removed[u] {
                queue.remove(&(deg[u], u));
                deg[u] -= 1;
                queue.insert((deg[u], u));
            }
        }
    }
    core
}

/// Betweenness of each node of a directed graph (`fwd[i]` is the successors of
/// `i`), by Brandes' algorithm from at most `samples` evenly spaced sources,
/// scaled up to the full node count.
pub fn betweenness(fwd: &[Vec<usize>], samples: usize) -> Vec<f64> {
    let n = fwd.len();
    let mut cb = vec![0.0f64; n];
    if n == 0 || samples == 0 {
        return cb;
    }
    let step = n.div_ceil(samples).max(1);
    let sources: Vec<usize> = (0..n).step_by(step).collect();
    for &s in &sources {
        let mut stack: Vec<usize> = Vec::new();
        let mut pred: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut sigma = vec![0.0f64; n];
        let mut dist = vec![-1i64; n];
        sigma[s] = 1.0;
        dist[s] = 0;
        let mut q = VecDeque::from([s]);
        while let Some(v) = q.pop_front() {
            stack.push(v);
            for &w in &fwd[v] {
                if dist[w] < 0 {
                    dist[w] = dist[v] + 1;
                    q.push_back(w);
                }
                if dist[w] == dist[v] + 1 {
                    sigma[w] += sigma[v];
                    pred[w].push(v);
                }
            }
        }
        let mut delta = vec![0.0f64; n];
        while let Some(w) = stack.pop() {
            for &v in &pred[w] {
                delta[v] += sigma[v] / sigma[w] * (1.0 + delta[w]);
            }
            if w != s {
                cb[w] += delta[w];
            }
        }
    }
    let scale = n as f64 / sources.len() as f64;
    for c in &mut cb {
        *c *= scale;
    }
    cb
}

/// k-core and betweenness of every function over every edge kind: the core
/// on the undirected graph, betweenness on the directed one.
pub fn core_metrics(m: &Model, samples: usize) -> BTreeMap<u32, (u32, u64)> {
    let addrs: Vec<u32> = m.funcs.values().filter(|f| !f.library).map(|f| f.addr).collect();
    let idx: BTreeMap<u32, usize> = addrs.iter().enumerate().map(|(i, &a)| (a, i)).collect();
    let mut nbr: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); addrs.len()];
    let mut fwd: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); addrs.len()];
    for e in &m.edges {
        if let (Some(&a), Some(&b)) = (idx.get(&e.from), idx.get(&e.to))
            && a != b
        {
            nbr[a].insert(b);
            nbr[b].insert(a);
            fwd[a].insert(b);
        }
    }
    let fwd: Vec<Vec<usize>> = fwd.into_iter().map(|s| s.into_iter().collect()).collect();
    let core = kcore(&nbr);
    let between = betweenness(&fwd, samples);
    addrs.iter().enumerate().map(|(i, &a)| (a, (core[i], (between[i] * 1000.0).round() as u64))).collect()
}

/// A cluster's rank: the functions the tick reaches times their betweenness
/// (each as a fraction of the largest), so a cluster the tick runs through
/// outranks a large unreached one and a pile of leaf helpers.
pub struct Ranked {
    pub id: u32,
    pub reach: usize,
    pub centrality: f64,
    pub score: f64,
}

pub fn rank_clusters(m: &Model, root: u32) -> Vec<Ranked> {
    let adj = Adj::new(m, false);
    let tick = adj.walk(root, true, u32::MAX);
    let max = m.analysis.values().map(|x| x.between).max().unwrap_or(0).max(1) as f64;
    let mut out: Vec<Ranked> = stored_clusters(m)
        .into_iter()
        .map(|c| {
            let reached: Vec<u32> = c.members.iter().copied().filter(|a| tick.contains_key(a)).collect();
            let centrality: f64 = reached.iter().map(|a| m.analysis[a].between as f64 / max).sum();
            Ranked { id: c.id, reach: reached.len(), centrality, score: reached.len() as f64 * centrality }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
    out
}

/// The stored k-core and betweenness: clusters ranked by tick reach times
/// centrality, then the functions with the highest betweenness.
pub fn core_report(m: &Model, root: u32, top: usize) -> Report {
    let ranked = rank_clusters(m, root);
    let clusters = stored_clusters(m);
    let by_func = touched_by_func(m);
    let size = |id: u32| clusters.iter().find(|c| c.id == id).map_or(0, |c| c.members.len());
    let mut text = format!("clusters ranked by tick reach x centrality (root {}); top {top}\n", m.fn_label(root));
    let _ = writeln!(text, "{:>5} {:>6} {:>6} {:>10} {:>10}  name", "id", "size", "reach", "centrality", "score");
    let mut cjs = Vec::new();
    for (i, r) in ranked.iter().enumerate() {
        let members = clusters.iter().find(|c| c.id == r.id).map(|c| c.members.as_slice()).unwrap_or(&[]);
        let regions = top_regions(m, &by_func, members, 3);
        let name = guess_name(m, members, &regions);
        if i < top {
            let _ = writeln!(text, "{:>5} {:>6} {:>6} {:>10.2} {:>10.1}  {name}", format!("c{}", r.id), size(r.id), r.reach, r.centrality, r.score);
        }
        if r.score > 0.0 {
            cjs.push(json!({"id": r.id, "size": size(r.id), "tick_reach": r.reach, "centrality": r.centrality, "score": r.score, "name": name}));
        }
    }
    let mut funcs: Vec<(u32, Metrics)> = m.analysis.iter().map(|(&a, &x)| (a, x)).filter(|(a, _)| m.funcs.get(a).is_some_and(|f| !f.library)).collect();
    funcs.sort_by(|a, b| b.1.between.cmp(&a.1.between).then(b.1.kcore.cmp(&a.1.kcore)).then(a.0.cmp(&b.0)));
    let max_core = funcs.iter().map(|f| f.1.kcore).max().unwrap_or(0);
    let _ = writeln!(text, "most central functions (max k-core {max_core}):");
    let _ = writeln!(text, "{:>10} {:>5} {:>5}  function", "between", "kcore", "clust");
    let mut fjs = Vec::new();
    for (i, (a, x)) in funcs.iter().enumerate().take(top.max(1)) {
        let _ = writeln!(text, "{:>10.1} {:>5} {:>5}  {}", x.between as f64 / 1000.0, x.kcore, format!("c{}", x.cluster), m.fn_label(*a));
        let mut v = fn_json(m, *a);
        v["rank"] = json!(i + 1);
        v["betweenness"] = json!(x.between as f64 / 1000.0);
        v["kcore"] = json!(x.kcore);
        v["cluster"] = json!(x.cluster);
        fjs.push(v);
    }
    Report { text, json: json!({"max_kcore": max_core, "clusters": cjs, "functions": fjs}) }
}

// ---------------------------------------------------------------------------
// cut
// ---------------------------------------------------------------------------

/// A cluster id: `c3`, or bare digits shorter than an address (`3`).
pub fn cluster_id(s: &str) -> Option<u32> {
    let digits = s.strip_prefix('c').unwrap_or(s);
    let explicit = s.starts_with('c') && !digits.is_empty();
    (digits.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() && (explicit || digits.len() < 4)).then(|| digits.parse::<u32>().ok()).flatten()
}

/// The set `cut` takes: cluster ids (`3,7` or `c3,c7`), or anything
/// [`parse_set`] takes (`@owned`, a file, names and addresses).
pub fn parse_cut_set(m: &Model, spec: &str) -> Result<BTreeSet<u32>> {
    let items: Vec<&str> = spec.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if !items.is_empty() && items.iter().all(|s| cluster_id(s).is_some()) {
        let ids: BTreeSet<u32> = items.iter().filter_map(|s| cluster_id(s)).collect();
        let set: BTreeSet<u32> = m.analysis.iter().filter(|(a, x)| ids.contains(&x.cluster) && m.funcs.contains_key(a)).map(|(&a, _)| a).collect();
        if set.is_empty() {
            bail!("no function is in cluster {} (run h2 graph clusters)", items.join(","));
        }
        return Ok(set);
    }
    parse_set(m, spec)
}

/// The interop surface of `inside`: every edge crossing its boundary with its
/// kind, and the [`boundary`] report (calls out and in, data both sides
/// touch, indirect call sites).
pub fn cut(m: &Model, inside: &BTreeSet<u32>) -> Report {
    let live = |a: u32| m.funcs.get(&a).is_some_and(|f| f.side != Side::Dropped);
    let mut out: BTreeMap<(u32, u32), BTreeSet<&str>> = BTreeMap::new();
    let mut inn: BTreeMap<(u32, u32), BTreeSet<&str>> = BTreeMap::new();
    for e in &m.edges {
        if e.from == e.to || !live(e.from) || !live(e.to) {
            continue;
        }
        match (inside.contains(&e.from), inside.contains(&e.to)) {
            (true, false) => {
                out.entry((e.from, e.to)).or_default().insert(&e.kind);
            }
            (false, true) => {
                inn.entry((e.from, e.to)).or_default().insert(&e.kind);
            }
            _ => {}
        }
    }
    let b = boundary(m, inside);
    let mut text = format!("cut of {} functions: {} edges out, {} edges in\n", inside.len(), out.len(), inn.len());
    let list = |title: &str, rows: &BTreeMap<(u32, u32), BTreeSet<&str>>, text: &mut String| -> Vec<Value> {
        let _ = writeln!(text, "{title}:");
        rows.iter()
            .map(|(&(from, to), kinds)| {
                let _ = writeln!(text, "  {} -> {}  <{}>", m.fn_label(from), m.fn_label(to), kinds.iter().copied().collect::<Vec<_>>().join(","));
                json!({"from": from, "to": to, "kinds": kinds})
            })
            .collect()
    };
    let out_js = list("edges out (inside calls outside)", &out, &mut text);
    let in_js = list("edges in (outside calls inside)", &inn, &mut text);
    text.push_str(&b.text);
    let mut js = b.json;
    js["edges_out"] = json!(out_js);
    js["edges_in"] = json!(in_js);
    Report { text, json: js }
}
