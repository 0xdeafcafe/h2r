//! `h2 graph build`: the image's functions, edges and data accesses
//! ([`analyze::access`], [`analyze::prune::Graph`]) with the ownership overlay
//! on top (docs/apps/cli/graph.md).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use analyze::access::{AccessTarget, CallVia};
use analyze::{Analysis, is_code_section};
use xbe::Xbe;

use super::model::{Acc, Edge, Func, Indirect, LiveIn, Location, Model, OwnerRow, Region, Side};
use crate::ghidra::export::Knowledge;

/// What the repository says about the image: who owns which function, what
/// things are called and which data is named.
#[derive(Debug, Default, Clone)]
pub struct Overlay {
    /// Functions Rust replaces.
    pub replaced: BTreeSet<u32>,
    /// Functions the lift leaves out.
    pub dropped: BTreeSet<u32>,
    /// One past each function's last byte (a function missing here ends
    /// where its bytes do).
    pub ends: BTreeMap<u32, u32>,
    pub names: BTreeMap<u32, String>,
    pub owners: Vec<OwnerRow>,
    pub regions: Vec<Region>,
    /// (Rust port, guest callee) pairs: a feature's replaced entries and the
    /// guest functions the same feature declares it calls.
    pub declared: BTreeSet<(u32, u32)>,
    /// Functions `h2 symbols` identified as XDK library code.
    pub library: BTreeSet<u32>,
    /// (caller, callee) pairs the engine's tick table gives: the game tick to
    /// each row's entry, and each row to the callees it declares. Declared
    /// edges too.
    pub tick: BTreeSet<(u32, u32)>,
}

/// The overlay the repository's own tables give: `k` is the knowledge export
/// (`crate::ghidra::export`) with the plan, the image and the labels added;
/// `feature_calls` are the guest callees each feature declares; `consts` the
/// extra address constants (the sim-bridge's stores).
pub fn overlay(
    x: &Xbe,
    k: &Knowledge,
    replaced: &emit::pruned::Replaced,
    feature_calls: &[(String, u32)],
    tick_edges: &[(u32, u32)],
    consts: &[crate::ghidra::scan::Const],
) -> Overlay {
    let is_data = |a: u32| x.sections.iter().any(|s| !is_code_section(s) && s.contains(a));
    let mut o = Overlay { replaced: replaced.entries.keys().copied().collect(), ..Overlay::default() };
    for f in &k.functions {
        o.ends.insert(f.start, f.end);
        if f.prune == "dropped" {
            o.dropped.insert(f.start);
        }
    }
    let ports: BTreeMap<u32, String> = replaced.entries.iter().map(|(&a, r)| (a, r.feature.clone())).collect();
    o.declared = analyze::tables::declared_edges(&ports, feature_calls);
    o.tick = tick_edges.iter().copied().collect();
    for l in &k.libraries {
        o.names.entry(l.addr).or_insert_with(|| l.name.clone());
        if l.kind != "Variable" {
            o.library.insert(l.addr);
        }
    }
    for p in k.points.iter().filter(|p| p.kind == "function") {
        o.names.insert(p.addr, p.name.clone());
    }
    for h in &k.owners {
        let side = if h.replaced {
            "rust"
        } else if h.kind == "host_answer" || h.kind == "data_word" {
            "host"
        } else {
            "hook"
        };
        o.owners.push(OwnerRow {
            addr: h.addr,
            side: side.to_owned(),
            point: h.point.clone(),
            feature: h.feature.clone(),
            label: h.label.clone(),
            kind: h.kind.clone(),
            source: h.source.clone().unwrap_or_default(),
        });
    }
    for &a in &replaced.calls {
        o.owners.push(OwnerRow {
            addr: a,
            side: "guest_call".to_owned(),
            point: o.names.get(&a).cloned().unwrap_or_default(),
            feature: String::new(),
            label: String::new(),
            kind: "guest_call".to_owned(),
            source: String::new(),
        });
    }
    for l in k.labels.iter().filter(|l| is_data(l.addr)) {
        o.regions.push(Region { name: l.name.clone(), addr: l.addr, size: 0, kind: l.kind.to_owned(), doc: l.doc.clone() });
    }
    for c in consts.iter().filter(|c| is_data(c.addr)) {
        o.regions.push(Region { name: format!("sim_bridge::{}", c.name), addr: c.addr, size: 0, kind: "sim-bridge".to_owned(), doc: c.source.clone() });
    }
    for d in &k.docs {
        for &a in d.addrs.iter().filter(|&&a| is_data(a)) {
            o.regions.push(Region { name: d.heading.clone(), addr: a, size: 0, kind: "doc".to_owned(), doc: format!("{}:{}", d.path, d.line) });
        }
    }
    o.regions.sort_by(|a, b| (a.addr, &a.name, &a.kind).cmp(&(b.addr, &b.name, &b.kind)));
    o.regions.dedup();
    o.owners.sort_by(|a, b| (a.addr, &a.side, &a.feature, &a.label, &a.kind).cmp(&(b.addr, &b.side, &b.feature, &b.label, &b.kind)));
    o.owners.dedup();
    o
}

/// The most functions between two library functions that are library code
/// too (the CRT and math helpers the signature database has no entry for).
const MAX_LIBRARY_GAP: usize = 8;

/// Marks the unnamed, unowned functions that lie between two library
/// functions, at most [`MAX_LIBRARY_GAP`] in a row: the XDK links a library's
/// objects together, so what sits inside the run is the library's.
fn fill_library_gaps(m: &mut Model, overlay: &Overlay) {
    let order: Vec<u32> = m.funcs.keys().copied().collect();
    let mut last_lib: Option<usize> = None;
    let mut fill = Vec::new();
    for (i, a) in order.iter().enumerate() {
        if m.funcs[a].library {
            if let Some(l) = last_lib
                && i - l > 1
                && i - l - 1 <= MAX_LIBRARY_GAP
            {
                fill.extend(order[l + 1..i].iter().copied().filter(|b| {
                    m.funcs[b].name.is_empty() && m.funcs[b].side == Side::Lifted && !overlay.names.contains_key(b)
                }));
            }
            last_lib = Some(i);
        }
    }
    let n = fill.len();
    for a in fill {
        if let Some(f) = m.funcs.get_mut(&a) {
            f.library = true;
        }
    }
    m.meta.insert("library_gap_functions".into(), n.to_string());
    m.meta.insert("library_functions".into(), m.funcs.values().filter(|f| f.library).count().to_string());
}

/// The most slots read from one table of code pointers.
const MAX_TABLE_SLOTS: u32 = 256;

/// The model of `analysis` with `overlay` applied.
pub fn from_analysis(x: &Xbe, analysis: &Analysis, overlay: &Overlay) -> Model {
    let facts = analyze::access::collect(x, analysis);
    let graph = analyze::prune::Graph::build(x, analysis);
    let mut m = Model::default();

    for (&addr, f) in &analysis.functions {
        let bytes = graph.functions.get(&addr).map_or(0, |n| n.bytes);
        let side = if overlay.replaced.contains(&addr) {
            Side::Rust
        } else if overlay.dropped.contains(&addr) {
            Side::Dropped
        } else {
            Side::Lifted
        };
        let section = x.sections.iter().find(|s| s.contains(addr)).map(|s| s.name.clone()).unwrap_or_default();
        m.funcs.insert(
            addr,
            Func {
                addr,
                end: overlay.ends.get(&addr).copied().unwrap_or(addr + bytes),
                bytes,
                section,
                source: format!("{:?}", f.source),
                name: overlay.names.get(&addr).cloned().unwrap_or_default(),
                side,
                library: overlay.library.contains(&addr),
            },
        );
    }
    fill_library_gaps(&mut m, overlay);

    // A target is a function entry, or an address inside one.
    let owner = |t: u32| -> Option<u32> {
        if m.funcs.contains_key(&t) { Some(t) } else { graph.interior.get(&t).copied().filter(|o| m.funcs.contains_key(o)) }
    };

    type Edges = BTreeMap<(u32, u32, &'static str), (u32, u32)>;
    fn add(edges: &mut Edges, from: u32, to: u32, kind: &'static str, site: u32) {
        if from == to {
            return;
        }
        let e = edges.entry((from, to, kind)).or_insert((site, 0));
        e.0 = e.0.min(site);
        e.1 += 1;
    }
    let mut edges = Edges::new();
    for (&from, f) in &facts {
        for c in &f.calls {
            if let Some(to) = owner(c.target) {
                add(&mut edges, from, to, c.kind.name(), c.site);
            }
        }
    }
    // Held code addresses and named tables, where no direct edge exists.
    let direct: BTreeSet<(u32, u32)> = edges.keys().map(|&(a, b, _)| (a, b)).collect();
    for (&from, node) in &graph.functions {
        for &r in &node.refs {
            if let Some(to) = owner(r)
                && !direct.contains(&(from, to))
            {
                add(&mut edges, from, to, "ref", from);
            }
        }
        for &loc in &node.data_refs {
            for i in 0..MAX_TABLE_SLOTS {
                let Some(&v) = graph.stored_at.get(&loc.wrapping_add(4 * i)) else { break };
                if let Some(to) = owner(v) {
                    add(&mut edges, from, to, "vtable", from);
                }
            }
        }
    }
    // Edges the code does not make (analyze::tables): a Rust port to the
    // guest functions its feature declares, a table's reader to the
    // functions the table stores, and a call through a constant table.
    let mut seen: BTreeSet<(u32, u32)> = edges.keys().map(|&(a, b, _)| (a, b)).collect();
    for &(port, callee) in &overlay.declared {
        if let (true, Some(to)) = (m.funcs.contains_key(&port), owner(callee)) {
            add(&mut edges, port, to, "declared", port);
        }
    }
    for &(from, callee) in &overlay.tick {
        if let (true, Some(to)) = (m.funcs.contains_key(&from), owner(callee)) {
            add(&mut edges, from, to, "declared", from);
        }
    }
    let held: BTreeMap<u32, BTreeSet<u32>> = graph.functions.iter().map(|(&a, n)| (a, n.data_addrs.clone())).collect();
    let taken = analyze::tables::address_taken(&graph.stored_at, &held);
    let mut taken_edges = taken.edges.clone();
    taken_edges.extend(analyze::tables::pointer_taken(&graph.stored_at, &graph.data_words, &held));
    for &(from, to) in &taken_edges {
        if !seen.contains(&(from, to)) && m.funcs.contains_key(&to) {
            add(&mut edges, from, to, "address_taken", from);
        }
    }
    for (&from, f) in &facts {
        for i in &f.indirect_calls {
            for to in analyze::tables::resolve(&graph.stored_at, i.via) {
                if let Some(to) = owner(to) {
                    seen.insert((from, to));
                    add(&mut edges, from, to, "indirect", i.site);
                }
            }
        }
    }
    m.meta.insert("orphan_tables".into(), taken.orphans.len().to_string());
    m.meta.insert("orphan_table_functions".into(), taken.orphans.iter().map(|t| t.slots.len()).sum::<usize>().to_string());
    m.edges = edges
        .into_iter()
        .map(|((from, to, kind), (site, n))| Edge { from, to, kind: kind.to_owned(), site, n })
        .collect();

    for (&from, f) in &facts {
        for i in &f.indirect_calls {
            let (via, global, off) = match i.via {
                CallVia::Vtable { global, slot } => ("vtable", global, slot),
                CallVia::Field { global, off } => ("field", global, off),
                CallVia::Variable(a) => ("variable", a, 0),
                CallVia::Table(a) => ("table", a, 0),
                CallVia::Unresolved => ("unresolved", 0, 0),
            };
            m.indirect.push(Indirect { from, site: i.site, via: via.to_owned(), global, off });
        }
        let mut agg: BTreeMap<(bool, u32, i32, u32, bool, bool, bool), (u32, u32)> = BTreeMap::new();
        for a in &f.accesses {
            let (ptr, base, off) = match a.target {
                AccessTarget::Absolute(addr) => (false, addr, 0),
                AccessTarget::Pointer { global, off } => (true, global, off),
            };
            let e = agg.entry((ptr, base, off, u32::from(a.size), a.read, a.write, a.indexed)).or_insert((a.site, 0));
            e.0 = e.0.min(a.site);
            e.1 += 1;
        }
        for ((ptr, base, off, size, read, write, indexed), (site, n)) in agg {
            m.accesses.push(Acc { func: from, base, off, ptr, size, read, write, indexed, site, n });
        }
    }

    m.regions = overlay.regions.clone();
    m.owners = overlay.owners.clone();
    m.meta.insert("functions".into(), m.funcs.len().to_string());
    m
}

/// Where the database goes unless `--db` says: `~/Library/Caches/h2recomp/graph/h2.db`.
/// Lift every function of the image and run the location analysis
/// (`locate`): the `locations` rows, and the `live_in` rows of `callees`.
pub fn locations(x: &Xbe, analysis: &Analysis, callees: &BTreeSet<u32>) -> anyhow::Result<(Vec<Location>, Vec<LiveIn>)> {
    let lifter = lift::Lifter::new(analysis, x)?;
    let all: Vec<u32> = analysis.functions.keys().copied().collect();
    let image = locate::Closure::build(&all, usize::MAX, |pc| lifter.lift(pc));
    let kernel: BTreeMap<u32, u32> = kernel::EXPORTS.iter().map(|e| (e.ordinal, e.cleanup())).collect();
    let a = locate::analyse(&image.functions, &locate::XbeImage::new(x), &kernel);
    Ok(location_rows(&a, callees))
}

/// [`locations`]' rows from a finished analysis.
pub fn location_rows(a: &locate::Analysis, callees: &BTreeSet<u32>) -> (Vec<Location>, Vec<LiveIn>) {
    use locate::report::{Verdict, verdict};
    let mut rows = Vec::new();
    for (&func, r) in &a.results {
        for site in &r.sites {
            let (v, class, reason) = match verdict(site) {
                Verdict::Resolved(c) => ("resolved", c.name(), ""),
                Verdict::Residue(why) => ("residue", "", why.name()),
            };
            rows.push(Location {
                func,
                site: site.pc,
                op: site.op.name().to_owned(),
                bytes: site.bytes,
                verdict: v.to_owned(),
                class: class.to_owned(),
                reason: reason.to_owned(),
                value: site.addr.to_string(),
            });
        }
    }
    let live = callees
        .iter()
        .filter_map(|&f| {
            let l = locate::report::live_in(a, f)?;
            let (regs, other, maybe) = l.describe();
            Some(LiveIn { addr: f, regs, maybe, other, args: l.args })
        })
        .collect();
    (rows, live)
}

pub fn default_db() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Caches/h2recomp/graph/h2.db")
}

/// Whether `p` can be the database (never a disc file).
pub fn check_db_path(p: &Path) -> anyhow::Result<()> {
    if p.extension().is_some_and(|e| e == "xbe" || e == "iso") {
        anyhow::bail!("{} would overwrite a disc file", p.display());
    }
    Ok(())
}
