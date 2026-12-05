//! `h2 graph grade`: ranks the library functions (XDK, CRT, D3D and kernel
//! code: `functions.lib`) by how much the game leans on them, so the user can
//! pick which to port (docs/apps/cli/graph.md, "Grading library code").
//!
//! | Grade | Meaning |
//! |---|---|
//! | A | reached from the tick or a render cluster, and no host replacement |
//! | B | reached, but a host replacement exists |
//! | C | game-reachable, but not from the tick or render paths |
//! | D | dead: no root reaches it |

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use serde_json::{Value, json};

use boot::coverage_ledger::Ledger;

use super::analysis::{guess_name, roots, stored_clusters};
use super::model::{Model, Side};
use super::query::{Adj, Report, TICK};
use super::ran;

/// A cluster whose guessed name holds one of these words is a render cluster.
const RENDER_WORDS: &[&str] = &["render", "draw", "hud", "gfx", "d3d", "shader", "particle", "light", "lens", "screen", "texture", "bitmap", "effect", "camera", "ui"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub addr: u32,
    pub grade: char,
    /// Direct call sites in game (non-library) code.
    pub calls: u32,
    /// Distinct game callers (any edge kind).
    pub callers: usize,
    /// `tick`, `render`, `tick+render` or empty.
    pub reach: &'static str,
    /// Largest k-core among the game callers (0 when `core` has not run).
    pub kcore: u32,
    pub host: bool,
    pub bytes: u32,
}

/// Everything forward of `from` over every edge kind.
fn closure(adj: &Adj, from: impl IntoIterator<Item = u32>) -> BTreeSet<u32> {
    let mut seen: BTreeSet<u32> = from.into_iter().collect();
    let mut q: VecDeque<u32> = seen.iter().copied().collect();
    while let Some(a) = q.pop_front() {
        for e in adj.out.get(&a).into_iter().flatten() {
            if seen.insert(e.to) {
                q.push_back(e.to);
            }
        }
    }
    seen
}

/// The grade of every library function, sorted by grade, then calls (most
/// first), then address.
pub fn rows(m: &Model) -> Vec<Row> {
    let adj = Adj::new(m, false);
    let tick = closure(&adj, m.funcs.contains_key(&TICK).then_some(TICK));
    let render_roots: Vec<u32> = stored_clusters(m)
        .iter()
        .filter(|c| {
            let name = guess_name(m, &c.members, &[]);
            name.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| RENDER_WORDS.contains(&w.to_ascii_lowercase().as_str()))
        })
        .flat_map(|c| c.members.iter().copied())
        .collect();
    let render = closure(&adj, render_roots);
    let alive = closure(&adj, roots(m, &[]));
    let host: BTreeSet<u32> = m.owners.iter().filter(|o| matches!(o.side.as_str(), "host" | "rust")).map(|o| o.addr).collect();

    let mut out = Vec::new();
    for f in m.funcs.values().filter(|f| f.library) {
        let mut calls = 0;
        let mut callers = BTreeSet::new();
        for e in adj.inn.get(&f.addr).into_iter().flatten() {
            if m.funcs.get(&e.from).is_some_and(|c| !c.library) && e.from != f.addr {
                callers.insert(e.from);
                if e.is_direct() {
                    calls += e.n;
                }
            }
        }
        let kcore = callers.iter().filter_map(|c| m.analysis.get(c)).map(|x| x.kcore).max().unwrap_or(0);
        let reach = match (tick.contains(&f.addr), render.contains(&f.addr)) {
            (true, true) => "tick+render",
            (true, false) => "tick",
            (false, true) => "render",
            _ => "",
        };
        let hosted = host.contains(&f.addr) || f.side == Side::Rust;
        let grade = match (reach.is_empty(), alive.contains(&f.addr), hosted) {
            (false, _, false) => 'A',
            (false, _, true) => 'B',
            (true, true, _) => 'C',
            (true, false, _) => 'D',
        };
        out.push(Row { addr: f.addr, grade, calls, callers: callers.len(), reach, kcore, host: hosted, bytes: f.bytes });
    }
    out.sort_by(|a, b| a.grade.cmp(&b.grade).then(b.calls.cmp(&a.calls)).then(a.addr.cmp(&b.addr)));
    out
}

#[cfg(test)]
pub fn grade(m: &Model, limit: usize) -> Report {
    grade_with(m, limit, None)
}

/// [`grade`] with a `ran` column from the coverage ledger, when there is one.
pub fn grade_with(m: &Model, limit: usize, ledger: Option<&Ledger>) -> Report {
    let all = rows(m);
    let ran = |addr: u32| ledger.map(|l| ran::of(l, [addr]));
    let mut count: BTreeMap<char, (usize, u64)> = ['A', 'B', 'C', 'D'].into_iter().map(|g| (g, (0, 0))).collect();
    for r in &all {
        let e = count.get_mut(&r.grade).expect("grade");
        e.0 += 1;
        e.1 += u64::from(r.bytes);
    }
    let mut text = format!("grade: {} library functions\n", all.len());
    for (g, (n, b)) in &count {
        let _ = writeln!(text, "  {g}: {n} functions, {b} bytes");
    }
    if stored_clusters(m).is_empty() {
        text.push_str("  (no clusters stored: render reach is empty; run h2 graph clusters)\n");
    }
    let _ = writeln!(
        text,
        "{:>2} {:>6} {:>7} {:<12} {:>5} {:>4} {:>6} {}function",
        "g",
        "calls",
        "callers",
        "reach",
        "kcore",
        "host",
        "bytes",
        if ledger.is_some() { "     ran  " } else { " " }
    );
    for r in all.iter().take(limit) {
        let _ = writeln!(
            text,
            "{:>2} {:>6} {:>7} {:<12} {:>5} {:>4} {:>6} {}{}",
            r.grade,
            r.calls,
            r.callers,
            if r.reach.is_empty() { "-" } else { r.reach },
            r.kcore,
            if r.host { "yes" } else { "no" },
            r.bytes,
            ran(r.addr).map_or(" ".to_string(), |x| format!("{:>8}  ", x.text())),
            m.fn_label(r.addr)
        );
    }
    let js: Vec<Value> = all
        .iter()
        .map(|r| {
            let mut v = json!({"addr": r.addr, "name": m.funcs[&r.addr].name, "grade": r.grade.to_string(), "calls": r.calls, "callers": r.callers,
                   "reach": r.reach, "kcore": r.kcore, "host_replacement": r.host, "bytes": r.bytes});
            if let Some(x) = ran(r.addr) {
                v["ran"] = x.json();
            }
            v
        })
        .collect();
    let counts: BTreeMap<String, Value> = count.iter().map(|(g, (n, b))| (g.to_string(), json!({"functions": n, "bytes": b}))).collect();
    Report { text, json: json!({"library_functions": all.len(), "grades": counts, "functions": js}) }
}
