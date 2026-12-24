//! `h2 graph islands`: single-entry regions of lifted code by dominator tree
//! (docs/apps/cli/graph.md, "Islands"). A function's region is everything it
//! dominates: code every path from a root reaches only through it, so owning
//! the region in Rust leaves one lifted-to-Rust entry.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{Result, bail};
use serde_json::json;

use boot::coverage_ledger::Ledger;

use super::model::{Model, Side};
use super::query::{Report, TICK};
use super::ran;

/// The fewest lifted, non-library functions a region needs to be listed.
pub const MIN_FUNCTIONS: usize = 5;
/// The most callers a listed entry has.
pub const MAX_CALLERS: usize = 3;
pub const DEFAULT_LIMIT: usize = 30;

/// The dominator tree of the call graph under a virtual root.
pub struct Doms {
    /// Node index to function address; the virtual root is the last node.
    addrs: Vec<u32>,
    index: BTreeMap<u32, usize>,
    root: usize,
    succ: Vec<Vec<usize>>,
    pred: Vec<Vec<usize>>,
    /// Nodes in dominator-tree preorder (reachable ones only); a node's
    /// subtree is `order[tin..tout]`.
    order: Vec<usize>,
    tin: Vec<usize>,
    tout: Vec<usize>,
    #[cfg(test)]
    idom: Vec<usize>,
    from_tick: Vec<bool>,
}

const NONE: usize = usize::MAX;

impl Doms {
    /// Edges of every kind but the root kinds (`address_taken`, `ref`,
    /// `vtable`: their targets are roots) and `declared` from a function
    /// that is not Rust. Roots: those targets, functions the analyser found
    /// as an entry, a code reference or a data pointer, and the tick.
    pub fn new(m: &Model) -> Doms {
        let addrs: Vec<u32> = m.funcs.keys().copied().chain(std::iter::once(0)).collect();
        let n = addrs.len();
        let root = n - 1;
        let index: BTreeMap<u32, usize> = addrs[..root].iter().enumerate().map(|(i, &a)| (a, i)).collect();
        let mut roots: BTreeSet<usize> = BTreeSet::new();
        for (&a, f) in &m.funcs {
            if matches!(f.source.as_str(), "Entry" | "CodeRef" | "DataPointer") {
                roots.insert(index[&a]);
            }
        }
        if let Some(&t) = index.get(&TICK) {
            roots.insert(t);
        }
        let mut succ: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
        for e in &m.edges {
            let (Some(&a), Some(&b)) = (index.get(&e.from), index.get(&e.to)) else { continue };
            if a == b {
                continue;
            }
            match e.kind.as_str() {
                "address_taken" | "ref" | "vtable" => {
                    roots.insert(b);
                }
                "declared" if m.funcs[&e.from].side != Side::Rust => {}
                _ => {
                    succ[a].insert(b);
                }
            }
        }
        Self::from_edges(addrs, index, succ, roots)
    }

    // Both graphs use a final virtual root. Discovery takes its edges
    // and roots from the actual keep walk, not the database overlay.
    pub(super) fn from_edges(
        addrs: Vec<u32>,
        index: BTreeMap<u32, usize>,
        mut succ: Vec<BTreeSet<usize>>,
        roots: BTreeSet<usize>,
    ) -> Self {
        let n = addrs.len();
        let root = n - 1;
        // Reachable from the tick without the virtual root.
        let mut from_tick = vec![false; n];
        if let Some(&t) = index.get(&TICK) {
            let mut q = vec![t];
            from_tick[t] = true;
            while let Some(x) = q.pop() {
                for &y in &succ[x] {
                    if !from_tick[y] {
                        from_tick[y] = true;
                        q.push(y);
                    }
                }
            }
        }
        succ[root] = roots;
        let succ: Vec<Vec<usize>> = succ.into_iter().map(|s| s.into_iter().collect()).collect();
        let mut pred: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (a, s) in succ.iter().enumerate() {
            for &b in s {
                pred[b].push(a);
            }
        }

        // Reverse postorder.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        seen[root] = true;
        let mut st = vec![(root, 0usize)];
        while let Some(top) = st.last_mut() {
            let v = top.0;
            if let Some(&w) = succ[v].get(top.1) {
                top.1 += 1;
                if !seen[w] {
                    seen[w] = true;
                    st.push((w, 0));
                }
            } else {
                post.push(v);
                st.pop();
            }
        }
        let rpo: Vec<usize> = post.into_iter().rev().collect();
        let mut num = vec![NONE; n];
        for (i, &v) in rpo.iter().enumerate() {
            num[v] = i;
        }

        // Cooper, Harvey and Kennedy.
        let mut idom = vec![NONE; n];
        idom[root] = root;
        let mut changed = true;
        while changed {
            changed = false;
            for &v in &rpo[1..] {
                let mut new = NONE;
                for &p in &pred[v] {
                    if idom[p] == NONE {
                        continue;
                    }
                    new = if new == NONE {
                        p
                    } else {
                        let (mut a, mut b) = (p, new);
                        while a != b {
                            while num[a] > num[b] {
                                a = idom[a];
                            }
                            while num[b] > num[a] {
                                b = idom[b];
                            }
                        }
                        a
                    };
                }
                if new != NONE && idom[v] != new {
                    idom[v] = new;
                    changed = true;
                }
            }
        }

        // Preorder over the dominator tree.
        let mut kids: Vec<Vec<usize>> = vec![Vec::new(); n];
        for &v in &rpo[1..] {
            kids[idom[v]].push(v);
        }
        let (mut order, mut tin, mut tout) = (vec![root], vec![NONE; n], vec![NONE; n]);
        tin[root] = 0;
        let mut st = vec![(root, 0usize)];
        while let Some(top) = st.last_mut() {
            let v = top.0;
            if let Some(&k) = kids[v].get(top.1) {
                top.1 += 1;
                tin[k] = order.len();
                order.push(k);
                st.push((k, 0));
            } else {
                tout[v] = order.len();
                st.pop();
            }
        }
        Doms { addrs, index, root, succ, pred, order, tin, tout, #[cfg(test)] idom, from_tick }
    }

    /// The function and everything it dominates, or `None` when no root
    /// reaches it.
    pub fn dominated(&self, entry: u32) -> Option<Vec<u32>> {
        let v = *self.index.get(&entry)?;
        (self.tin[v] != NONE).then(|| self.subtree(v).iter().map(|&x| self.addrs[x]).collect())
    }

    /// The function's immediate dominator; `None` under the virtual root
    /// (a root, or no root reaches it).
    #[cfg(test)]
    pub fn idom(&self, addr: u32) -> Option<u32> {
        let v = *self.index.get(&addr)?;
        let d = self.idom[v];
        (d != NONE && d != self.root && d != v).then(|| self.addrs[d])
    }

    /// Nodes a joint replacement disconnects in this fixed graph. Two
    /// entries together can own a cycle that neither dominates alone.
    pub(super) fn disconnected(&self, entries: &BTreeSet<u32>) -> BTreeSet<u32> {
        let mut cut = vec![false; self.addrs.len()];
        for entry in entries {
            cut[self.index[entry]] = true;
        }
        let mut seen = vec![false; self.addrs.len()];
        let mut work = vec![self.root];
        seen[self.root] = true;
        while let Some(v) = work.pop() {
            for &next in &self.succ[v] {
                if !cut[next] && !seen[next] {
                    seen[next] = true;
                    work.push(next);
                }
            }
        }
        self.order.iter().filter(|&&i| !seen[i]).map(|&i| self.addrs[i]).collect()
    }

    fn subtree(&self, v: usize) -> &[usize] {
        &self.order[self.tin[v]..self.tout[v]]
    }

    fn contains(&self, v: usize, x: usize) -> bool {
        self.tin[v] != NONE && self.tin[x] != NONE && self.tin[v] <= self.tin[x] && self.tin[x] < self.tout[v]
    }
}

/// A region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Island {
    pub entry: u32,
    pub bytes: u32,
    pub functions: usize,
    pub callers: usize,
    pub is_root: bool,
    pub globals: usize,
    pub wshared: usize,
    pub calls_rust: usize,
    pub tick: bool,
}

/// Every qualifying region, largest first (no caller or containment filter).
pub fn regions(m: &Model, d: &Doms) -> Vec<Island> {
    // Per function: the globals it touches and the ones it writes; per
    // global: how many functions touch and write it.
    let mut touched: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut written: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut accessors: BTreeMap<u32, usize> = BTreeMap::new();
    let mut writers: BTreeMap<u32, usize> = BTreeMap::new();
    for a in &m.accesses {
        touched.entry(a.func).or_default().insert(a.base);
        if a.write {
            written.entry(a.func).or_default().insert(a.base);
        }
    }
    for &g in touched.values().flatten() {
        *accessors.entry(g).or_default() += 1;
    }
    for &g in written.values().flatten() {
        *writers.entry(g).or_default() += 1;
    }
    let rust = |x: usize| m.funcs.get(&d.addrs[x]).is_some_and(|f| f.side == Side::Rust);
    let mut out = Vec::new();
    for v in 0..d.root {
        let f = &m.funcs[&d.addrs[v]];
        if d.tin[v] == NONE || f.side != Side::Lifted || f.library {
            continue;
        }
        let s = d.subtree(v);
        let lifted: Vec<u32> = s
            .iter()
            .map(|&x| &m.funcs[&d.addrs[x]])
            .filter(|f| f.side == Side::Lifted && !f.library)
            .map(|f| f.bytes)
            .collect();
        if lifted.len() < MIN_FUNCTIONS {
            continue;
        }
        let mut inside: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        for &x in s {
            let a = d.addrs[x];
            for &g in touched.get(&a).into_iter().flatten() {
                inside.entry(g).or_default().0 += 1;
            }
            for &g in written.get(&a).into_iter().flatten() {
                inside.entry(g).or_default().1 += 1;
            }
        }
        let wshared = inside
            .iter()
            .filter(|&(g, &(nin, win))| {
                (win > 0 && accessors.get(g).copied().unwrap_or(0) > nin)
                    || (writers.get(g).copied().unwrap_or(0) > win && nin > 0)
            })
            .count();
        let calls_rust = s.iter().filter(|&&x| !rust(x)).flat_map(|&x| d.succ[x].iter()).filter(|&&w| rust(w)).count();
        out.push(Island {
            entry: d.addrs[v],
            bytes: lifted.iter().sum(),
            functions: lifted.len(),
            callers: d.pred[v].iter().filter(|&&p| p != d.root).count(),
            is_root: d.pred[v].contains(&d.root),
            globals: inside.len(),
            wshared,
            calls_rust,
            tick: d.from_tick[v],
        });
    }
    out.sort_by_key(|r| std::cmp::Reverse((r.bytes, r.functions, r.entry)));
    out
}

/// The regions worth porting: maximal ones with few callers, largest first.
pub fn listing(m: &Model, d: &Doms, limit: usize) -> Vec<Island> {
    let mut shown: Vec<Island> = Vec::new();
    for r in regions(m, d) {
        let v = d.index[&r.entry];
        if shown.iter().any(|s| d.contains(d.index[&s.entry], v)) || r.callers > MAX_CALLERS {
            continue;
        }
        shown.push(r);
        if shown.len() >= limit {
            break;
        }
    }
    shown
}

#[cfg(test)]
pub fn islands(m: &Model, limit: usize) -> Report {
    islands_with(m, limit, None)
}

/// [`islands`] with a `ran` column from the coverage ledger, when there is
/// one: entries into the region's lifted functions, `never` when sessions
/// counted them and none was entered, `-` when none did.
pub fn islands_with(m: &Model, limit: usize, ledger: Option<&Ledger>) -> Report {
    let d = Doms::new(m);
    let shown = listing(m, &d, limit);
    let mut text = String::from(if ledger.is_some() {
        "| bytes | fns | entry | callers | root | globals | wshared | calls to Rust | tick | ran |\n|---:|---:|---|---:|:-:|---:|---:|---:|:-:|---:|\n"
    } else {
        "| bytes | fns | entry | callers | root | globals | wshared | calls to Rust | tick |\n|---:|---:|---|---:|:-:|---:|---:|---:|:-:|\n"
    });
    let mut js = Vec::new();
    for i in &shown {
        let name = &m.funcs[&i.entry].name;
        let members: Vec<_> = d.dominated(i.entry).unwrap_or_default().into_iter()
            .filter(|a| m.funcs.get(a).is_some_and(|f| f.side == Side::Lifted && !f.library))
            .collect();
        let ran = ledger.map(|l| ran::of(l, members.iter().copied()));
        let _ = writeln!(
            text,
            "| {} | {} | `{:#010x}` {} | {} | {} | {} | {} | {} | {} |{}",
            i.bytes,
            i.functions,
            i.entry,
            name,
            i.callers,
            if i.is_root { "y" } else { "-" },
            i.globals,
            i.wshared,
            i.calls_rust,
            if i.tick { "y" } else { "-" },
            ran.map_or(String::new(), |x| format!(" {} |", x.text()))
        );
        let mut v = json!({"entry": i.entry, "name": name, "bytes": i.bytes, "functions": i.functions, "members": members, "callers": i.callers,
            "root": i.is_root, "globals": i.globals, "wshared": i.wshared, "calls_rust": i.calls_rust, "tick_reaches": i.tick});
        if let Some(x) = ran {
            v["ran"] = x.json();
        }
        js.push(v);
    }
    if shown.is_empty() {
        text.push_str("\nNo region qualifies.\n");
    }
    Report { text, json: json!({"islands": js}) }
}

/// The members of the region `entry` dominates, for `brief --island`.
pub fn members(m: &Model, entry: u32) -> Result<BTreeSet<u32>> {
    match Doms::new(m).dominated(entry) {
        Some(v) => Ok(v.into_iter().collect()),
        None => bail!("no root reaches {}: it has no region", m.fn_label(entry)),
    }
}
