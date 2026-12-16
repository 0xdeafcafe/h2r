//! The engine map's numbers from the call and data graph
//! (docs/retail/engine-map/README.md).
//!
//! Reads the graph database read-only (`h2 graph build`, docs/apps/cli/graph.md)
//! and puts each function in one of the fifteen groups of
//! docs/engine/sim-bridge/lifted-to-rust-map.md, by the owner map
//! (owner_map.rs) plus three rules: library sections are Maths/CRT/XDK,
//! 0xa4000..0xb5270 is Network, and a function below 0x2d0000 at an address
//! not a multiple of 16 is UI/HUD unless its window is first person.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use anyhow::{Result, bail};
use serde_json::{Map, Value};

use super::owner_map::owner;
use super::sqlite;

const USAGE: &str = "\
cargo xtask probe engine-map [--db FILE] <command>

  groups              size, sides and owner-map confidence per group
  calls               the group-to-group matrix of direct call pairs
  data                the writer-to-reader matrix of shared globals
  group \"UI/HUD\"      one group: calls in and out, entries, globals
  order 0x137fe0      a function's direct callees in call-site order
  --db FILE           another database (default ~/Library/Caches/h2recomp/graph/h2.db)
";

/// The fifteen groups and the owner-map families each takes.
const GROUPS: [(&str, &[&str]); 15] = [
    ("AI", &["ai."]),
    ("HaloScript", &["hs", "ai.hs"]),
    ("Physics/Havok", &["havok", "havok_glue"]),
    ("Animation", &["anim"]),
    (
        "Objects/units/weapons/vehicles",
        &["obj", "light", "unit", "dmg", "biped", "veh", "weap", "dev", "model"],
    ),
    ("Collision", &["coll"]),
    ("Effects", &["fx", "func"]),
    ("Players/input/camera/FP", &["players", "camera", "fp", "input"]),
    ("Game engine", &["gameeng"]),
    ("Network", &["net"]),
    ("UI/HUD", &["ui"]),
    ("Render front-end", &["render"]),
    ("Sound", &["sound"]),
    ("Cache/tags/IO/pools/shell", &["cache", "main", "data"]),
    ("Maths/CRT/XDK", &["math", "crt"]),
];
const SHORT: [&str; 15] = [
    "AI", "HS", "PHY", "ANM", "OBJ", "COL", "FX", "PLY", "GE", "NET", "UI", "RND", "SND", "SHL", "XDK",
];
const XDK: usize = 14;
const LIBRARY_SECTIONS: [&str; 6] = ["D3D", "DSOUND", "WMADEC", "XNET", "XONLINE", "XPP"];

/// One row of a `sqlite::query` result.
pub type Row = Map<String, Value>;

/// An integer column (0 when absent).
pub fn int(row: &Row, key: &str) -> u64 {
    row.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// A text column ("" when absent).
pub fn text(row: &Row, key: &str) -> String {
    row.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// A count per key that remembers the order keys first appeared in, as
/// Python's `Counter` does.
#[derive(Default)]
struct Tally {
    keys: Vec<String>,
    vals: Vec<u64>,
    idx: HashMap<String, usize>,
}

impl Tally {
    fn add(&mut self, key: &str, n: u64) {
        if let Some(i) = self.idx.get(key) {
            self.vals[*i] += n;
        } else {
            self.idx.insert(key.to_string(), self.keys.len());
            self.keys.push(key.to_string());
            self.vals.push(n);
        }
    }

    /// Every key in first-seen order.
    fn items(&self) -> Vec<(String, u64)> {
        self.keys.iter().cloned().zip(self.vals.iter().copied()).collect()
    }

    /// The `n` largest, ties in first-seen order.
    fn most_common(&self, n: usize) -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> = self.keys.iter().cloned().zip(self.vals.iter().copied()).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1));
        v.truncate(n);
        v
    }
}

/// `{'a': 1, 'b': 2}`, the way Python prints a dict.
fn py_dict(items: &[(String, u64)]) -> String {
    let parts: Vec<String> = items.iter().map(|(k, v)| format!("'{k}': {v}")).collect();
    format!("{{{}}}", parts.join(", "))
}

/// `[('a', 1), ('b', 2)]`, the way Python prints a list of pairs.
fn py_pairs(items: &[(String, u64)]) -> String {
    let parts: Vec<String> = items.iter().map(|(k, v)| format!("('{k}', {v})")).collect();
    format!("[{}]", parts.join(", "))
}

/// The group of a function: an index into `GROUPS`.
fn group_of(addr: u32, section: &str) -> usize {
    if LIBRARY_SECTIONS.contains(&section) || section.starts_with("BINK") {
        return XDK;
    }
    let mut family = owner(addr).0;
    if (0xa4000..0xb5270).contains(&addr) {
        family = "net";
    }
    if addr < 0x2d0000 && addr % 16 != 0 && family != "fp" {
        family = "ui";
    }
    if family == "hs" || family == "ai.hs" {
        return 1;
    }
    if family.starts_with("ai.") {
        return 0;
    }
    for (i, (_, families)) in GROUPS.iter().enumerate() {
        if families.contains(&family) {
            return i;
        }
    }
    XDK
}

struct Func {
    size: u64,
    name: String,
    side: String,
    group: usize,
    conf: &'static str,
}

/// Per global: the groups that touched it and the functions of each, in the
/// order the groups first appeared.
type Touch = HashMap<u32, Vec<(usize, BTreeSet<u32>)>>;

fn touch(map: &mut Touch, base: u32, group: usize, func: u32) {
    let v = map.entry(base).or_default();
    for e in v.iter_mut() {
        if e.0 == group {
            e.1.insert(func);
            return;
        }
    }
    let mut s = BTreeSet::new();
    s.insert(func);
    v.push((group, s));
}

fn matrix(cell: &dyn Fn(usize, usize) -> u64) {
    let head: Vec<String> = SHORT.iter().map(|s| format!("{s:>5}")).collect();
    println!("       {}", head.join(" "));
    for a in 0..GROUPS.len() {
        let row: Vec<String> = (0..GROUPS.len()).map(|b| format!("{:>5}", cell(a, b))).collect();
        println!("{:>6} {}", SHORT[a], row.join(" "));
    }
}

fn parse_hex(s: &str) -> Result<u32> {
    let t = s.trim_start_matches("0x").trim_start_matches("0X");
    match u32::from_str_radix(t, 16) {
        Ok(v) => Ok(v),
        Err(_) => bail!("not a hex address: {s}"),
    }
}

pub fn run(args: &[String]) -> Result<bool> {
    let mut args: Vec<String> = args.to_vec();
    let mut db: PathBuf = sqlite::default_db();
    if let Some(i) = args.iter().position(|a| a == "--db") {
        if i + 1 >= args.len() {
            bail!("--db needs a file");
        }
        db = PathBuf::from(&args[i + 1]);
        args.drain(i..i + 2);
    }
    if args.is_empty() {
        print!("{USAGE}");
        return Ok(false);
    }
    let cmd = args[0].clone();
    match cmd.as_str() {
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            return Ok(true);
        }
        "groups" | "calls" | "data" => {}
        "group" | "order" => {
            if args.len() < 2 {
                bail!("{cmd} needs an argument\n\n{USAGE}");
            }
        }
        _ => {
            print!("{USAGE}");
            return Ok(false);
        }
    }

    let mut fns: BTreeMap<u32, Func> = BTreeMap::new();
    for r in sqlite::query(&db, "select addr, bytes, section, name, side from functions order by addr")? {
        let addr = int(&r, "addr") as u32;
        let section = text(&r, "section");
        fns.insert(
            addr,
            Func {
                size: int(&r, "bytes"),
                name: text(&r, "name"),
                side: text(&r, "side"),
                group: group_of(addr, &section),
                conf: owner(addr).1,
            },
        );
    }

    if cmd == "order" {
        let addr = parse_hex(&args[1])?;
        let sql = format!(
            "select callee, kind, site from calls where caller = {addr} and kind in ('call','tail','branch') order by site"
        );
        for r in sqlite::query(&db, &sql)? {
            let callee = int(&r, "callee") as u32;
            let site = int(&r, "site");
            let (name, group) = match fns.get(&callee) {
                Some(f) => (f.name.clone(), GROUPS[f.group].0.to_string()),
                None => (String::new(), "None".to_string()),
            };
            println!("0x{site:x} 0x{callee:x} {name} {group} {}", text(&r, "kind"));
        }
        return Ok(true);
    }

    // Direct call pairs between groups, in first-seen order.
    let mut pairs: Vec<((usize, usize), u64)> = Vec::new();
    let mut pair_idx: HashMap<(usize, usize), usize> = HashMap::new();
    let mut callers: HashMap<u32, BTreeSet<u32>> = HashMap::new();
    for r in sqlite::query(
        &db,
        "select caller, callee from calls where kind in ('call','tail','branch') order by rowid",
    )? {
        let caller = int(&r, "caller") as u32;
        let callee = int(&r, "callee") as u32;
        let (Some(cf), Some(ce)) = (fns.get(&caller), fns.get(&callee)) else {
            continue;
        };
        if cf.group != ce.group {
            let key = (cf.group, ce.group);
            if let Some(i) = pair_idx.get(&key) {
                pairs[*i].1 += 1;
            } else {
                pair_idx.insert(key, pairs.len());
                pairs.push((key, 1));
            }
            callers.entry(callee).or_default().insert(caller);
        }
    }

    let mut writers: Touch = HashMap::new();
    let mut readers: Touch = HashMap::new();
    for r in sqlite::query(
        &db,
        "select func, base, rd, wr from accesses where rd != 0 or wr != 0 order by rowid",
    )? {
        let func = int(&r, "func") as u32;
        let base = int(&r, "base") as u32;
        let Some(f) = fns.get(&func) else {
            continue;
        };
        if int(&r, "wr") != 0 {
            touch(&mut writers, base, f.group, func);
        }
        if int(&r, "rd") != 0 {
            touch(&mut readers, base, f.group, func);
        }
    }
    let mut names: HashMap<u32, String> = HashMap::new();
    for r in sqlite::query(&db, "select name, addr from regions order by rowid")? {
        names.entry(int(&r, "addr") as u32).or_insert_with(|| text(&r, "name"));
    }

    let pair_count = |a: usize, b: usize| -> u64 {
        match pair_idx.get(&(a, b)) {
            Some(i) => pairs[*i].1,
            None => 0,
        }
    };

    match cmd.as_str() {
        "groups" => {
            for (gi, (name, _)) in GROUPS.iter().enumerate() {
                let mut count = 0u64;
                let mut bytes = 0u64;
                let mut sides = Tally::default();
                let mut conf = Tally::default();
                for f in fns.values() {
                    if f.group == gi {
                        count += 1;
                        bytes += f.size;
                        sides.add(&f.side, 1);
                        conf.add(f.conf, 1);
                    }
                }
                println!(
                    "{name}: {count} functions, {bytes} bytes, {}, owner map {}",
                    py_dict(&sides.items()),
                    py_dict(&conf.items()),
                );
            }
        }
        "calls" => matrix(&pair_count),
        "data" => {
            let mut flows: HashMap<(usize, usize), u64> = HashMap::new();
            let mut bases: BTreeSet<u32> = BTreeSet::new();
            bases.extend(writers.keys().copied());
            bases.extend(readers.keys().copied());
            for base in &bases {
                let (Some(w), Some(r)) = (writers.get(base), readers.get(base)) else {
                    continue;
                };
                for (wg, _) in w {
                    for (rg, _) in r {
                        if wg != rg {
                            *flows.entry((*wg, *rg)).or_insert(0) += 1;
                        }
                    }
                }
            }
            matrix(&|a, b| flows.get(&(a, b)).copied().unwrap_or(0));
        }
        _ => {
            let name = args[1].clone();
            let gi: Option<usize> = GROUPS.iter().position(|(n, _)| *n == name);
            let mut inbound: Vec<(String, u64)> = Vec::new();
            let mut outbound: Vec<(String, u64)> = Vec::new();
            for ((a, b), v) in &pairs {
                if Some(*b) == gi {
                    inbound.push((SHORT[*a].to_string(), *v));
                }
                if Some(*a) == gi {
                    outbound.push((SHORT[*b].to_string(), *v));
                }
            }
            inbound.sort_by_key(|x| std::cmp::Reverse(x.1));
            outbound.sort_by_key(|x| std::cmp::Reverse(x.1));
            println!("in  {}", py_pairs(&inbound));
            println!("out {}", py_pairs(&outbound));
            let mut entries: Vec<(usize, u32, Vec<(String, u64)>)> = Vec::new();
            if let Some(gi) = gi {
                for (a, f) in &fns {
                    if f.group != gi {
                        continue;
                    }
                    let Some(cs) = callers.get(a) else {
                        continue;
                    };
                    let mut by = Tally::default();
                    let mut n = 0usize;
                    for c in cs {
                        if let Some(cf) = fns.get(c) {
                            if cf.group != gi {
                                n += 1;
                                by.add(SHORT[cf.group], 1);
                            }
                        }
                    }
                    if n > 0 {
                        entries.push((n, *a, by.most_common(4)));
                    }
                }
            }
            println!("entries: {}", entries.len());
            entries.sort_by_key(|x| std::cmp::Reverse((x.0, x.1)));
            for (n, a, by) in entries.iter().take(25) {
                let nm = fns.get(a).map(|f| f.name.clone()).unwrap_or_default();
                println!("  0x{a:x} {nm} {n} {}", py_dict(by));
            }
            println!("globals written and read outside:");
            let mut rows: Vec<(u64, u32, usize, Vec<(String, u64)>)> = Vec::new();
            if let Some(gi) = gi {
                for (base, w) in &writers {
                    let Some(mine) = w.iter().find(|e| e.0 == gi) else {
                        continue;
                    };
                    let mut out: Vec<(String, u64)> = Vec::new();
                    let mut sum = 0u64;
                    if let Some(rs) = readers.get(base) {
                        for (rg, fs) in rs {
                            if *rg != gi {
                                out.push((SHORT[*rg].to_string(), fs.len() as u64));
                                sum += fs.len() as u64;
                            }
                        }
                    }
                    if !out.is_empty() {
                        rows.push((sum, *base, mine.1.len(), out));
                    }
                }
            }
            rows.sort_by_key(|x| std::cmp::Reverse((x.0, x.1)));
            for (_, base, nw, out) in rows.iter().take(20) {
                let nm = names.get(base).cloned().unwrap_or_default();
                println!("  0x{base:x} {nm} writers {nw} readers {}", py_dict(out));
            }
        }
    }
    Ok(true)
}
