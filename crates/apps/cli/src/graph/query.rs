//! The `h2 graph` queries: pure functions over a [`Model`], each returning
//! its text and its JSON (docs/apps/cli/graph.md).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::model::{Acc, Edge, Model, Side};

/// The game tick, the root of `vital` and the default `reach` question.
pub const TICK: u32 = 0x137fe0;

pub struct Report {
    pub text: String,
    pub json: Value,
}

/// The edges between functions, indexed both ways. `direct` keeps only
/// calls, tails, branches and switch cases: not the addresses code holds
/// or the tables it names.
pub struct Adj<'a> {
    pub m: &'a Model,
    pub out: BTreeMap<u32, Vec<&'a Edge>>,
    pub inn: BTreeMap<u32, Vec<&'a Edge>>,
}

impl<'a> Adj<'a> {
    pub fn new(m: &'a Model, direct: bool) -> Adj<'a> {
        let mut out: BTreeMap<u32, Vec<&Edge>> = BTreeMap::new();
        let mut inn: BTreeMap<u32, Vec<&Edge>> = BTreeMap::new();
        for e in &m.edges {
            if (direct && !e.is_direct()) || !m.funcs.contains_key(&e.from) || !m.funcs.contains_key(&e.to) {
                continue;
            }
            out.entry(e.from).or_default().push(e);
            inn.entry(e.to).or_default().push(e);
        }
        Adj { m, out, inn }
    }

    fn next(&self, a: u32, forward: bool) -> impl Iterator<Item = (u32, &'a Edge)> + '_ {
        let map = if forward { &self.out } else { &self.inn };
        map.get(&a).into_iter().flatten().map(move |e| (if forward { e.to } else { e.from }, *e))
    }

    /// Breadth-first from `root`: each reached function's depth and the
    /// edge it was first reached by. `max` bounds the depth.
    pub fn walk(&self, root: u32, forward: bool, max: u32) -> BTreeMap<u32, (u32, Option<&'a Edge>)> {
        let mut seen: BTreeMap<u32, (u32, Option<&Edge>)> = BTreeMap::new();
        seen.insert(root, (0, None));
        let mut q = VecDeque::from([root]);
        while let Some(a) = q.pop_front() {
            let d = seen[&a].0;
            if d >= max {
                continue;
            }
            for (b, e) in self.next(a, forward) {
                if let std::collections::btree_map::Entry::Vacant(v) = seen.entry(b) {
                    v.insert((d + 1, Some(e)));
                    q.push_back(b);
                }
            }
        }
        seen
    }
}

/// An address (`0x137fe0`, or bare hex of four digits or more), or a name.
/// An address inside a function is that function.
pub fn resolve(m: &Model, s: &str) -> Result<u32> {
    let t = s.trim();
    let want = t.to_ascii_lowercase();
    let hits: Vec<u32> = m.funcs.values().filter(|f| f.name.to_ascii_lowercase() == want).map(|f| f.addr).collect();
    match hits.as_slice() {
        [a] => return Ok(*a),
        [] => {}
        many => bail!("{t:?} names {} functions: {}", many.len(), many.iter().map(|a| format!("{a:#x}")).collect::<Vec<_>>().join(", ")),
    }
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"));
    let digits = hex.or_else(|| (t.len() >= 4 && t.chars().all(|c| c.is_ascii_hexdigit())).then_some(t));
    match digits.and_then(|d| u32::from_str_radix(d, 16).ok()) {
        Some(a) => m.function_containing(a).ok_or_else(|| anyhow::anyhow!("{a:#x} is in no function")),
        None => bail!("no function named {t:?} (give an address)"),
    }
}

fn fn_json(m: &Model, a: u32) -> Value {
    match m.funcs.get(&a) {
        Some(f) => json!({"addr": a, "name": f.name, "side": f.side.name(), "bytes": f.bytes}),
        None => json!({"addr": a}),
    }
}

/// `callers` (backward) or `callees` (forward) of `root`, to `depth`.
pub fn neighbours(m: &Model, root: u32, forward: bool, depth: u32, direct: bool) -> Report {
    let adj = Adj::new(m, direct);
    let seen = adj.walk(root, forward, depth);
    let mut rows: Vec<(u32, u32, &Edge)> = seen.iter().filter_map(|(&a, &(d, e))| e.map(|e| (d, a, e))).collect();
    rows.sort_by_key(|&(d, a, _)| (d, a));
    let word = if forward { "callees" } else { "callers" };
    let mut text = format!("{word} of {} to depth {depth}: {}\n", m.fn_label(root), rows.len());
    let mut js = Vec::new();
    for (d, a, e) in &rows {
        let via = if forward { e.from } else { e.to };
        let _ = writeln!(text, "{}{} <{}> from {via:#x}", "  ".repeat(*d as usize), m.fn_label(*a), e.kind);
        let mut v = fn_json(m, *a);
        v["depth"] = json!(d);
        v["kind"] = json!(e.kind);
        v["via"] = json!(via);
        js.push(v);
    }
    if forward {
        let ind: Vec<_> = m.indirect.iter().filter(|i| seen.contains_key(&i.from)).collect();
        if !ind.is_empty() {
            let unresolved = ind.iter().filter(|i| i.via == "unresolved").count();
            let _ = writeln!(text, "{} indirect call sites in this closure ({unresolved} unresolved)", ind.len());
        }
    }
    Report { text, json: json!({"root": fn_json(m, root), "direction": word, "depth": depth, word: js}) }
}

/// The shortest chain of edges from `a` to `b`.
pub fn path(m: &Model, a: u32, b: u32, direct: bool) -> Report {
    let adj = Adj::new(m, direct);
    let seen = adj.walk(a, true, u32::MAX);
    if !seen.contains_key(&b) {
        return Report {
            text: format!("no path from {} to {}\n", m.fn_label(a), m.fn_label(b)),
            json: json!({"from": fn_json(m, a), "to": fn_json(m, b), "path": Value::Null}),
        };
    }
    let mut chain = vec![(b, None::<&Edge>)];
    let mut at = b;
    while let Some(&(_, Some(e))) = seen.get(&at) {
        at = e.from;
        chain.push((at, Some(e)));
    }
    chain.reverse();
    // chain[i].1 is the edge that was taken from chain[i].0 to the next
    let mut text = format!("path of {} edges\n", chain.len() - 1);
    let mut js = Vec::new();
    for (i, (f, _)) in chain.iter().enumerate() {
        let kind = chain[i].1.map(|e| e.kind.clone());
        let _ = writeln!(text, "{}{}{}", if i == 0 { "" } else { "-> " }, m.fn_label(*f), kind.as_ref().map(|k| format!("   <{k}>")).unwrap_or_default());
        let mut v = fn_json(m, *f);
        v["kind_to_next"] = json!(kind);
        js.push(v);
    }
    Report { text, json: json!({"from": fn_json(m, a), "to": fn_json(m, b), "path": js}) }
}

/// Everything `root` can reach, split by who runs it.
pub fn reach(m: &Model, root: u32, direct: bool, limit: usize) -> Report {
    let adj = Adj::new(m, direct);
    let seen = adj.walk(root, true, u32::MAX);
    let mut by_side: BTreeMap<Side, (usize, u64)> = BTreeMap::new();
    for a in seen.keys() {
        let f = &m.funcs[a];
        let e = by_side.entry(f.side).or_default();
        e.0 += 1;
        e.1 += u64::from(f.bytes);
    }
    // Edges that leave the lifted part for Rust and back.
    let mut lifted_to_rust = 0;
    let mut rust_to_lifted = 0;
    for a in seen.keys() {
        for (b, _) in adj.next(*a, true) {
            match (m.funcs[a].side, m.funcs[&b].side) {
                (Side::Lifted, Side::Rust) => lifted_to_rust += 1,
                (Side::Rust, Side::Lifted) => rust_to_lifted += 1,
                _ => {}
            }
        }
    }
    let mut text = format!("reach of {}: {} functions\n", m.fn_label(root), seen.len());
    for (side, (n, bytes)) in &by_side {
        let _ = writeln!(text, "  {:<8} {n:>6} functions {bytes:>9} bytes", side.name());
    }
    let _ = writeln!(text, "  edges lifted->rust {lifted_to_rust}, rust->lifted {rust_to_lifted}");
    let mut order: Vec<(u32, u32)> = seen.iter().map(|(&a, &(d, _))| (d, a)).collect();
    order.sort();
    let _ = writeln!(text, "first {limit} by depth (--limit N, --json for all):");
    for (d, a) in order.iter().take(limit) {
        let _ = writeln!(text, "  {d:>3} {}", m.fn_label(*a));
    }
    let sides: Value = by_side.iter().map(|(s, (n, b))| (s.name().to_owned(), json!({"functions": n, "bytes": b}))).collect::<serde_json::Map<_, _>>().into();
    let all: Vec<Value> = order
        .iter()
        .map(|&(d, a)| {
            let mut v = fn_json(m, a);
            v["depth"] = json!(d);
            v
        })
        .collect();
    Report {
        text,
        json: json!({"root": fn_json(m, root), "total": seen.len(), "sides": sides,
            "lifted_to_rust_edges": lifted_to_rust, "rust_to_lifted_edges": rust_to_lifted, "functions": all}),
    }
}

/// What `touches` matched: a region's addresses.
fn region_targets(m: &Model, what: &str) -> Result<Vec<(String, u32)>> {
    let t = what.trim();
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"));
    if let Some(d) = hex
        && let Ok(a) = u32::from_str_radix(d, 16)
    {
        return Ok(vec![(m.region_name(a), a)]);
    }
    let want = t.to_ascii_lowercase();
    let mut hits: Vec<(String, u32)> = m
        .regions
        .iter()
        .filter(|r| r.name.to_ascii_lowercase() == want)
        .map(|r| (r.name.clone(), r.addr))
        .collect();
    if hits.is_empty() {
        hits = m
            .regions
            .iter()
            .filter(|r| r.name.to_ascii_lowercase().contains(&want))
            .map(|r| (r.name.clone(), r.addr))
            .collect();
    }
    hits.sort();
    hits.dedup();
    if hits.is_empty() {
        bail!("no region named {t:?} (h2 graph regions lists them; or give an address)");
    }
    Ok(hits)
}

/// Functions that read or write a region, or the bytes `[addr, addr+span)`.
/// `[G]` itself is an absolute access; `[[G] + off]` is the region the
/// pointer stored at G names, shown as `via ptr`.
pub fn touches(m: &Model, what: &str, span: u32) -> Result<Report> {
    let targets = region_targets(m, what)?;
    #[derive(Default)]
    struct Row {
        read: bool,
        write: bool,
        abs: BTreeSet<i64>,
        ptr: BTreeSet<i32>,
    }
    let mut text = String::new();
    let mut js = Vec::new();
    for (name, addr) in targets {
        let hi = addr.saturating_add(span.max(1));
        let mut rows: BTreeMap<u32, Row> = BTreeMap::new();
        for a in m.accesses.iter().filter(|a| (addr..hi).contains(&a.base)) {
            let r = rows.entry(a.func).or_default();
            r.read |= a.read;
            r.write |= a.write;
            if a.ptr {
                r.ptr.insert(a.off);
            } else {
                r.abs.insert(i64::from(a.base) + i64::from(a.off));
            }
        }
        let _ = writeln!(text, "{name} ({addr:#010x}): {} functions", rows.len());
        let mut fj = Vec::new();
        let mut order: Vec<_> = rows.iter().collect();
        order.sort_by_key(|(a, r)| (!r.write, **a));
        for (a, r) in order {
            let rw = format!("{}{}", if r.read { "R" } else { "-" }, if r.write { "W" } else { "-" });
            let mut via = Vec::new();
            if !r.abs.is_empty() {
                via.push(format!("abs {}", r.abs.iter().take(6).map(|o| format!("{o:#x}")).collect::<Vec<_>>().join(",")));
            }
            if !r.ptr.is_empty() {
                via.push(format!("ptr +{}", r.ptr.iter().take(8).map(|o| format!("{o:#x}")).collect::<Vec<_>>().join(",")));
            }
            let _ = writeln!(text, "  {rw} {}   {}", m.fn_label(*a), via.join("; "));
            let mut v = fn_json(m, *a);
            v["read"] = json!(r.read);
            v["write"] = json!(r.write);
            v["abs"] = json!(r.abs);
            v["ptr_offsets"] = json!(r.ptr);
            fj.push(v);
        }
        js.push(json!({"region": name, "addr": addr, "span": span.max(1), "functions": fj}));
    }
    Ok(Report { text, json: json!({"touches": js}) })
}

/// The named regions, optionally filtered by a substring.
pub fn regions(m: &Model, filter: Option<&str>) -> Report {
    let mut touched: BTreeMap<u32, usize> = BTreeMap::new();
    for a in &m.accesses {
        *touched.entry(a.base).or_default() += 1;
    }
    let f = filter.map(str::to_ascii_lowercase);
    let mut rows: Vec<_> = m
        .regions
        .iter()
        .filter(|r| f.as_ref().is_none_or(|f| r.name.to_ascii_lowercase().contains(f)))
        .collect();
    rows.sort_by_key(|r| (r.addr, r.name.clone()));
    let mut text = String::new();
    let mut js = Vec::new();
    for r in rows {
        let n = touched.get(&r.addr).copied().unwrap_or(0);
        let _ = writeln!(text, "{:#010x} {:<10} {:<40} {n} access rows", r.addr, r.kind, r.name);
        js.push(json!({"name": r.name, "addr": r.addr, "size": r.size, "kind": r.kind, "doc": r.doc, "access_rows": n}));
    }
    Report { text, json: json!({"regions": js}) }
}

/// A set of functions to own: a file (`parse_replaced` format, names allowed),
/// `@owned` (everything replaced today) or a comma list.
pub fn parse_set(m: &Model, spec: &str) -> Result<BTreeSet<u32>> {
    if spec == "@owned" {
        return Ok(m.funcs.values().filter(|f| f.side == Side::Rust).map(|f| f.addr).collect());
    }
    let items: Vec<String> = if std::path::Path::new(spec).is_file() {
        std::fs::read_to_string(spec)?
            .lines()
            .map(|l| l.split('#').next().unwrap_or("").trim().split_whitespace().next().unwrap_or("").to_owned())
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        spec.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()
    };
    if items.is_empty() {
        bail!("the set is empty");
    }
    items.iter().map(|i| resolve(m, i)).collect()
}

/// The interop surface of owning `inside` in Rust.
pub fn boundary(m: &Model, inside: &BTreeSet<u32>) -> Report {
    let outside = |a: u32| m.funcs.get(&a).is_some_and(|f| f.side != Side::Dropped) && !inside.contains(&a);

    // Calls crossing out: callee outside, grouped by callee.
    let mut out_calls: BTreeMap<u32, BTreeSet<(u32, String)>> = BTreeMap::new();
    let mut in_calls: BTreeMap<u32, BTreeSet<(u32, String)>> = BTreeMap::new();
    for e in &m.edges {
        if e.from == e.to || !m.funcs.contains_key(&e.from) || !m.funcs.contains_key(&e.to) {
            continue;
        }
        if inside.contains(&e.from) && outside(e.to) {
            out_calls.entry(e.to).or_default().insert((e.from, e.kind.clone()));
        } else if inside.contains(&e.to) && outside(e.from) {
            in_calls.entry(e.to).or_default().insert((e.from, e.kind.clone()));
        }
    }
    let indirect: Vec<_> = m.indirect.iter().filter(|i| inside.contains(&i.from)).collect();

    // Data both sides touch, by region.
    #[derive(Default)]
    struct Use {
        in_r: BTreeSet<u32>,
        in_w: BTreeSet<u32>,
        out_r: BTreeSet<u32>,
        out_w: BTreeSet<u32>,
    }
    let key = |a: &Acc| -> (bool, u32) {
        let base = if a.ptr { a.base } else { m.region_at(a.base).map_or(a.base, |r| r.addr) };
        (a.ptr, base)
    };
    let mut uses: BTreeMap<(bool, u32), Use> = BTreeMap::new();
    for a in &m.accesses {
        let side_in = inside.contains(&a.func);
        if !side_in && !outside(a.func) {
            continue;
        }
        let u = uses.entry(key(a)).or_default();
        let (r, w) = if side_in { (&mut u.in_r, &mut u.in_w) } else { (&mut u.out_r, &mut u.out_w) };
        if a.read {
            r.insert(a.func);
        }
        if a.write {
            w.insert(a.func);
        }
    }
    let shared: Vec<_> = uses
        .iter()
        .filter(|(_, u)| (!u.in_r.is_empty() || !u.in_w.is_empty()) && (!u.out_r.is_empty() || !u.out_w.is_empty()))
        .collect();

    let mut text = format!(
        "boundary of {} functions: {} callees outside, {} entry points called from outside, {} shared regions, {} indirect call sites\n",
        inside.len(),
        out_calls.len(),
        in_calls.len(),
        shared.len(),
        indirect.len()
    );
    let _ = writeln!(text, "calls out (a generator must call these in the lift):");
    let mut out_js = Vec::new();
    for (callee, from) in &out_calls {
        let _ = writeln!(text, "  {}  <- {} inside callers", m.fn_label(*callee), from.len());
        out_js.push(json!({"callee": fn_json(m, *callee), "from": from.iter().map(|(f, k)| json!({"addr": f, "kind": k})).collect::<Vec<_>>()}));
    }
    let _ = writeln!(text, "calls in (the lift must call into Rust here):");
    let mut in_js = Vec::new();
    for (callee, from) in &in_calls {
        let _ = writeln!(text, "  {}  <- {} outside callers", m.fn_label(*callee), from.len());
        in_js.push(json!({"entry": fn_json(m, *callee), "from": from.iter().map(|(f, k)| json!({"addr": f, "kind": k})).collect::<Vec<_>>()}));
    }
    let _ = writeln!(text, "shared data (R/W by inside | outside, functions):");
    let mut sh_js = Vec::new();
    for ((ptr, base), u) in &shared {
        let name = if *ptr { format!("[{}]", m.region_name(*base)) } else { m.region_name(*base) };
        let both_write = !u.in_w.is_empty() && !u.out_w.is_empty();
        let _ = writeln!(
            text,
            "  {name:<40} in r{} w{} | out r{} w{}{}",
            u.in_r.len(),
            u.in_w.len(),
            u.out_r.len(),
            u.out_w.len(),
            if both_write { "  both write" } else { "" }
        );
        sh_js.push(json!({"region": name, "addr": base, "pointer_target": ptr,
            "inside_readers": u.in_r, "inside_writers": u.in_w, "outside_readers": u.out_r, "outside_writers": u.out_w,
            "both_write": both_write}));
    }
    if !indirect.is_empty() {
        let _ = writeln!(text, "indirect calls from inside:");
        for i in &indirect {
            let _ = writeln!(text, "  {:#010x} in {:#x}: {} {}", i.site, i.from, i.via, if i.global == 0 { String::new() } else { format!("{}+{:#x}", m.region_name(i.global), i.off) });
        }
    }
    let ind_js: Vec<_> =
        indirect.iter().map(|i| json!({"site": i.site, "caller": i.from, "via": i.via, "global": i.global, "off": i.off})).collect();
    Report {
        text,
        json: json!({"inside": inside, "calls_out": out_js, "calls_in": in_js, "shared_data": sh_js, "indirect_calls": ind_js}),
    }
}

/// Which functions to rank in `vital`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideFilter {
    Only(Side),
    All,
}

/// Ranks the functions the tick reaches by how many tick functions call
/// them, then by how much of the tick they reach.
pub fn vital(m: &Model, root: u32, direct: bool, side: SideFilter, top: usize) -> Report {
    let adj = Adj::new(m, direct);
    let tick = adj.walk(root, true, u32::MAX);
    let order: Vec<u32> = tick.keys().copied().collect();
    let idx: BTreeMap<u32, usize> = order.iter().enumerate().map(|(i, &a)| (a, i)).collect();
    let fwd: Vec<Vec<usize>> = order
        .iter()
        .map(|a| adj.next(*a, true).filter_map(|(b, _)| idx.get(&b).copied()).collect())
        .collect();

    let mut touched: BTreeMap<u32, BTreeSet<(bool, u32)>> = BTreeMap::new();
    for a in &m.accesses {
        touched.entry(a.func).or_default().insert((a.ptr, a.base));
    }

    // Descendants within the tick: one search per function, stamped.
    let mut stamp = vec![usize::MAX; order.len()];
    let mut stack = Vec::new();
    let mut rows: Vec<Value> = Vec::new();
    let mut ranked: Vec<(usize, usize, u32, usize)> = Vec::new(); // (fan_in_tick, descendants, addr, i)
    for (i, &a) in order.iter().enumerate() {
        let f = &m.funcs[&a];
        let keep = match side {
            SideFilter::All => true,
            SideFilter::Only(s) => f.side == s,
        };
        if !keep || a == root || f.library {
            continue;
        }
        let mut n = 0usize;
        stack.push(i);
        stamp[i] = i;
        while let Some(x) = stack.pop() {
            for &y in &fwd[x] {
                if stamp[y] != i {
                    stamp[y] = i;
                    n += 1;
                    stack.push(y);
                }
            }
        }
        let callers: BTreeSet<u32> = adj.inn.get(&a).into_iter().flatten().map(|e| e.from).filter(|c| tick.contains_key(c) && *c != a).collect();
        ranked.push((callers.len(), n, a, i));
    }
    ranked.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)).then(x.2.cmp(&y.2)));
    let all_callers = |a: u32| adj.inn.get(&a).map_or(0, |v| v.iter().map(|e| e.from).collect::<BTreeSet<_>>().len());
    let mut text = format!(
        "vital: {} functions reachable from {}, {} ranked ({}); top {top} by tick callers, then tick descendants\n",
        tick.len(),
        m.fn_label(root),
        ranked.len(),
        match side {
            SideFilter::All => "all sides",
            SideFilter::Only(s) => s.name(),
        }
    );
    let _ = writeln!(text, "{:>6} {:>6} {:>5} {:>5} {:>7}  function", "callers", "desc", "depth", "data", "bytes");
    for (rank, &(fan, desc, a, _)) in ranked.iter().enumerate() {
        let f = &m.funcs[&a];
        let data = touched.get(&a).map_or(0, BTreeSet::len);
        let depth = tick[&a].0;
        if rank < top {
            let _ = writeln!(text, "{fan:>6} {desc:>6} {depth:>5} {data:>5} {:>7}  {}", f.bytes, m.fn_label(a));
        }
        let mut v = fn_json(m, a);
        v["rank"] = json!(rank + 1);
        v["tick_callers"] = json!(fan);
        v["all_callers"] = json!(all_callers(a));
        v["tick_descendants"] = json!(desc);
        v["depth"] = json!(depth);
        v["regions_touched"] = json!(data);
        rows.push(v);
    }
    Report { text, json: json!({"root": fn_json(m, root), "reachable": tick.len(), "ranked": rows}) }
}
