//! `cargo xtask gen hs-gen`: the HaloScript builtin generator
//! (docs/formats/hs/hs_vm.md, "The generator").
//!
//! Reads the retail evaluator of each builtin gap, classifies its shape from
//! the disassembly and emits the Rust for the shapes that are mechanical:
//!
//!   sim-script  natives/generated.rs   Spec, body and `GeneratedHost` trait method
//!   engine      hs_runtime/host/generated.rs   the `GuestHost` impl
//!   sim-bridge  hs_differential/builtins/generated_cases.rs   the argument sets
//!   sim-script  natives/guest_calls.rs   the guest calls and their evaluator table
//!
//! An evaluator is `unpack + one call`: it unpacks its arguments (`0x209d50`),
//! loads them from the unpacked cells, calls one leaf and answers (`0x209ae0`).
//! The shapes:
//!
//!   rust-leaf   the leaf has a hand-written port (an `HS leaf` declaration in
//!               engine/src/hs_runtime/host/leaves.rs): emitted and run.
//!   guest-call  the leaf has no port: emitted as a guest call (`SoundCall`) in
//!               sim-script natives/guest_calls.rs, when every input is a cell
//!               or a constant and the leaf reads no other register.
//!   guest-leaf  the leaf has no port and the guest call would guess: hand-port.
//!   store       unpack + stores to a global or a field: hand-port.
//!   other       a branch, an unknown instruction, several calls: hand-port.
//!
//! The report ends with the hand-port list (address, name, reason).
//!
//! Usage:
//!   cargo xtask gen hs-gen                 report the shapes of the census's gaps
//!   cargo xtask gen hs-gen --emit          write the four generated files
//!   cargo xtask gen hs-gen --eval 0x2a2280=cinematic_lighting_set_primary_light ...
//!                                          add evaluators the census does not reach
//!   cargo xtask gen hs-gen --drop 0x2a2280 leave an evaluator out (one whose cases
//!                                          did not match its lifted evaluator)
//!
//! Needs `h2` on PATH, `$H2_XBE` (the disc's default.xbe) and, for the gap list,
//! the disc (`cargo xtask gen crash-census` reads the same).

mod analyse;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;

use self::analyse::{Analysis, Call, Shape, V, analyse, disasm, guest_check, num};
use super::crash_census::scan::{Sc, find, is_hex_lc, is_hex_us, is_word, text};
use super::crash_census::{self, Xbe};

const FUNCTION_TABLE: u32 = 0x4744E0;
const TYPE_NAMES: u32 = 0x46FF00;

/// Where the generated files and their inputs live.
struct Paths {
    repo: PathBuf,
    natives: PathBuf,
    host: PathBuf,
    cases: PathBuf,
    leaves: PathBuf,
    guest: PathBuf,
    dropped: PathBuf,
}

fn paths() -> Paths {
    let repo = crash_census::repo();
    let rw = repo.join("crates").join("engine");
    Paths {
        natives: rw.join("sim-script/src/natives/generated.rs"),
        host: rw.join("engine/src/hs_runtime/host/generated.rs"),
        cases: rw.join("sim-bridge/src/sim_native/hs_differential/builtins/generated_cases.rs"),
        leaves: rw.join("engine/src/hs_runtime/host/leaves.rs"),
        guest: rw.join("sim-script/src/natives/guest_calls.rs"),
        dropped: repo.join("scripts/hs-gen-dropped.txt"),
        repo,
    }
}

// ------------------------------------------------------------------ the image

/// One builtin of the function table: its return type, parameter types and evaluator.
struct Entry {
    ret: String,
    ps: Vec<String>,
    ev: i64,
}

/// The builtin table, indexed by builtin.
fn catalog(xbe: &Xbe) -> Result<Vec<Entry>> {
    let mut types = Vec::new();
    for i in 0..62u32 {
        types.push(xbe.cstr(xbe.u32(TYPE_NAMES + 4 * i)?)?);
    }
    let ty = |i: usize| types.get(i).cloned().ok_or_else(|| anyhow!("type index {i} past the type names"));
    let mut out = Vec::new();
    for i in 0..911u32 {
        let d = xbe.u32(FUNCTION_TABLE + 4 * i)?;
        let h = xbe.read(d, 14)?;
        if h.len() < 14 {
            bail!("a short builtin header at {d:#x}");
        }
        let ret = u16::from_le_bytes([h[0], h[1]]) as usize;
        let ev = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as i64;
        let count = u16::from_le_bytes([h[12], h[13]]) as usize;
        let mut ps = Vec::new();
        if count > 0 {
            let raw = xbe.read(d + 14, 2 * count)?;
            if raw.len() < 2 * count {
                bail!("a short parameter list at {d:#x}");
            }
            for k in 0..count {
                ps.push(ty(u16::from_le_bytes([raw[2 * k], raw[2 * k + 1]]) as usize)?);
            }
        }
        out.push(Entry { ret: ty(ret)?, ps, ev });
    }
    Ok(out)
}

fn xbe_path(repo: &Path) -> Option<String> {
    if let Ok(p) = std::env::var("H2_XBE")
        && !p.is_empty()
    {
        return Some(p);
    }
    if let Ok(d) = std::env::var("H2_DISC")
        && !d.is_empty()
    {
        let real = fs::canonicalize(&d).unwrap_or_else(|_| PathBuf::from(&d));
        if let Some(dir) = real.parent() {
            let cand = dir.join("default.xbe");
            if cand.exists() {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    let cand = repo.join("disc/default.xbe");
    cand.exists().then(|| cand.to_string_lossy().into_owned())
}

// ------------------------------------------------------------------ the rust

/// The Rust type of a loaded width.
fn rust_of_width(w: u8) -> Result<&'static str> {
    match w {
        1 => Ok("u8"),
        2 => Ok("u16"),
        4 => Ok("u32"),
        w => bail!("no Rust type for a {w}-byte cell"),
    }
}

/// `re.sub(r"\W", "_", s)`.
fn snake(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

/// The retail call target identifies the port, even when several evaluators
/// share it. Bind its documented signature to the following Rust declaration.
fn ported_leaves(source: &str) -> Result<BTreeMap<i64, &str>> {
    let signature = Regex::new(r"^/// HS leaf `0x([0-9a-f]{8})\([^`]*\)`")?;
    let declaration = Regex::new(r"^pub\s+fn\s+(leaf_[a-z][a-z0-9]*(?:_[a-z0-9]+)*)\s*\(")?;
    let mut ports = BTreeMap::new();
    let mut names = HashSet::new();
    let mut pending = None;
    for (i, line) in source.lines().enumerate() {
        let line = line.trim();
        let at = i + 1;
        if line.starts_with("/// HS leaf") {
            let caps = signature.captures(line).ok_or_else(|| anyhow!("line {at}: malformed HS leaf signature"))?;
            let addr = i64::from_str_radix(&caps[1], 16)?;
            if addr == 0 || pending.is_some() {
                bail!("line {at}: null or repeated HS leaf annotation");
            }
            pending = Some(addr);
        } else if line.starts_with("///") {
            continue;
        } else if let Some(addr) = pending.take() {
            let caps = declaration.captures(line).ok_or_else(|| anyhow!("line {at}: expected pub fn leaf_<name> for {addr:#010x}"))?;
            let name = caps.get(1).unwrap().as_str();
            if let Some(previous) = ports.insert(addr, name) {
                bail!("line {at}: duplicate HS leaf address {addr:#010x} ({previous} and {name})");
            }
            if !names.insert(name) {
                bail!("line {at}: duplicate HS leaf name {name}");
            }
        } else if line.starts_with("pub fn leaf_") || declaration.is_match(line) {
            bail!("line {at}: missing HS leaf signature for {line}");
        }
    }
    if let Some(addr) = pending {
        bail!("missing declaration for HS leaf {addr:#010x}");
    }
    if ports.is_empty() {
        bail!("no HS leaf ports found");
    }
    Ok(ports)
}

/// `Spec::new(0x..., "name"` with the spacing the generated files use: (evaluator, name).
fn generated_specs(b: &[u8], underscores: bool) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = find(b, i, b"Spec::new(") {
        i = k + 1;
        let mut s = Sc::at(b, k + 10);
        if !s.lit("0x") {
            continue;
        }
        let h = if underscores { s.run(is_hex_us) } else { s.run(is_hex_lc) };
        if h.is_empty() || !s.lit(", \"") {
            continue;
        }
        let n = s.run(is_word);
        if n.is_empty() || !s.lit("\"") {
            continue;
        }
        if let Ok(ev) = num(&format!("0x{}", text(h))) {
            out.push((ev, text(n)));
        }
        i = s.p;
    }
    out
}

/// `Spec::new(\s*0x...`: every evaluator a file registers, whatever follows.
fn spec_evaluators(b: &[u8]) -> Vec<i64> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = find(b, i, b"Spec::new(") {
        i = k + 1;
        let mut s = Sc::at(b, k + 10);
        s.ws();
        if !s.lit("0x") {
            continue;
        }
        let h = s.run(is_hex_us);
        if h.is_empty() {
            continue;
        }
        if let Ok(ev) = num(&format!("0x{}", text(h))) {
            out.push(ev);
        }
        i = s.p;
    }
    out
}

/// The leaf's inputs in call order: stack arguments from the last push (the
/// first parameter of a stdcall) then the register inputs (ecx, edx, eax,
/// then xmm0..7; a leaf's Rust parameters follow this order).
fn leaf_signature(call: &Call) -> Vec<V> {
    let mut ins: Vec<V> = call.stack.iter().rev().cloned().collect();
    let mut seen: Vec<V> = Vec::new();
    for (_, v) in &call.regs {
        // A register copied from another (`mov eax,esi`) is one input.
        if !seen.contains(v) {
            seen.push(v.clone());
            ins.push(v.clone());
        }
    }
    ins
}

// ------------------------------------------------------------------ the cases

const REALS: [&str; 12] = [
    "0x00000000",
    "0x7fc00000",
    "0x7f800000",
    "0x3f800000",
    "0xbf800000",
    "0x3f000000",
    "0x40490fdb",
    "0xc0490fdb",
    "0x7f7fffff",
    "0x00000001",
    "0x42c80000",
    "0x3fc90fdb",
];

/// A number as the cases write it: decimal up to 9, else hex.
fn lit_n(v: u64) -> String {
    if v > 9 { format!("{v:#x}") } else { v.to_string() }
}

/// Argument values by hs type; every list holds the edge values the branches
/// of a body can tell apart.
fn values(ty: &str) -> Vec<String> {
    let nums = |v: &[u64]| v.iter().map(|&x| lit_n(x)).collect::<Vec<_>>();
    let strs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let longs = || nums(&[0, 1, 0xFFFF_FFFF, 0x7FFF_FFFF, 0x8000_0000, 30, 2]);
    match ty {
        "real" => strs(&REALS),
        "short" | "ai_line" | "enum" => nums(&[0, 1, 0xFFFF, 0x7FFF, 0x8000, 30, 2]),
        "long" => longs(),
        "boolean" => nums(&[0, 1, 2, 0x102]),
        "object_list" | "list" => strs(&["w.lists[0]", "w.lists[1]", "u32::MAX", "w.lists[0] ^ 0x0001_0000"]),
        "object" | "unit" | "vehicle" | "weapon" | "device" | "scenery" | "effect_scenery" => {
            strs(&["w.objects[0]", "w.objects[1]", "w.objects[2]", "u32::MAX", "w.objects[0] ^ 0x0001_0000", "0x8000_0040"])
        }
        "ai" | "ai_actor" | "ai_squad" | "ai_group" => strs(&["w.ai[0]", "w.ai[1]", "w.ai[2]", "w.ai[3]", "w.ai[4]", "w.ai[5]"]),
        "trigger_volume" | "cutscene_flag" | "cutscene_camera_point" | "cutscene_title" | "cutscene_recording" => {
            nums(&[0, 1, 2, 3, 0xFFFF, 0xFFFF_FFFF])
        }
        _ => longs(),
    }
}

/// The argument rows of one evaluator: the first values, a rotation through
/// every list, and each parameter alone off its first value.
fn case_rows(ptypes: &[String]) -> Vec<Vec<String>> {
    let vs: Vec<Vec<String>> = ptypes.iter().map(|t| values(t)).collect();
    if vs.is_empty() {
        return vec![Vec::new()];
    }
    let mut rows: Vec<Vec<String>> = vec![vs.iter().map(|v| v[0].clone()).collect()];
    let longest = vs.iter().map(|v| v.len()).max().unwrap_or(0);
    for i in 0..longest + 3 {
        rows.push(vs.iter().enumerate().map(|(j, v)| v[(i + j) % v.len()].clone()).collect());
    }
    // Each parameter alone off its first value.
    for (j, v) in vs.iter().enumerate() {
        for x in &v[1..] {
            let mut r: Vec<String> = vs.iter().map(|u| u[0].clone()).collect();
            r[j] = x.clone();
            rows.push(r);
        }
    }
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    rows.into_iter().filter(|r| seen.insert(r.clone())).collect()
}

// ------------------------------------------------------------------ the driver

/// One evaluator the run looked at.
struct Row {
    a: Analysis,
    ev: i64,
    names: Vec<String>,
    ret: String,
    ps: Vec<String>,
}

impl Row {
    fn label(&self) -> String {
        let names: Vec<&str> = self.names.iter().take(2).map(|s| s.as_str()).collect();
        format!("{:#x} {}({}) -> {}", self.ev, names.join("/"), self.ps.join(", "), self.ret)
    }

    fn short_names(&self) -> String {
        self.names.iter().take(2).map(|s| s.as_str()).collect::<Vec<_>>().join("/")
    }

    fn name(&self) -> Result<&str> {
        self.names.first().map(|s| s.as_str()).ok_or_else(|| anyhow!("evaluator {:#x} has no name", self.ev))
    }
}

/// evaluator -> sorted builtin names, from every disc map's reached list.
fn names_by_evaluator() -> Result<BTreeMap<i64, BTreeSet<String>>> {
    let mut out: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    for (name, _) in crash_census::disc_maps()? {
        let (calls, rc) = crash_census::map_builtins(&name)?;
        if rc == 0 {
            for (_idx, bname, _args, ev) in calls {
                out.entry(ev as i64).or_default().insert(bname);
            }
        }
    }
    Ok(out)
}

#[derive(PartialEq)]
enum Mode {
    None,
    Eval,
    Drop,
}

pub fn run(args: &[String]) -> Result<bool> {
    let mut emit_files = false;
    let mut evals: Vec<String> = Vec::new();
    let mut drops: Vec<String> = Vec::new();
    let mut mode = Mode::None;
    for a in args {
        match a.as_str() {
            "--emit" => {
                emit_files = true;
                mode = Mode::None;
            }
            "--eval" => mode = Mode::Eval,
            "--drop" => mode = Mode::Drop,
            s if s.starts_with("--") => bail!("unknown option {s}\nusage: cargo xtask gen hs-gen [--emit] [--eval 0xADDR=name ...] [--drop 0xADDR ...]"),
            _ => match mode {
                Mode::Eval => evals.push(a.clone()),
                Mode::Drop => drops.push(a.clone()),
                Mode::None => bail!("unexpected argument {a}"),
            },
        }
    }

    let p = paths();
    let source = fs::read_to_string(&p.leaves).with_context(|| format!("reading {}", p.leaves.display()))?;
    let ported = ported_leaves(&source).with_context(|| format!("invalid ports in {}", p.leaves.display()))?;
    let Some(xbe_file) = xbe_path(&p.repo) else { bail!("set $H2_XBE to the disc's default.xbe") };
    let xbe = Xbe::open(&xbe_file)?;
    let cat = catalog(&xbe)?;
    let mut by_ev: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, e) in cat.iter().enumerate() {
        by_ev.entry(e.ev).or_default().push(i);
    }

    // The census: the gap evaluators and the names the maps call them by.
    let specs = crash_census::native_specs()?;
    let hook = crash_census::hooked()?;
    let (gaps, _reach) = crash_census::hs_gaps(&specs, &hook)?;
    let names = names_by_evaluator()?;
    let mut wanted: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for (ev, g) in &gaps {
        let mut v: Vec<String> = g.names.values().cloned().collect();
        v.sort();
        wanted.insert(*ev as i64, v);
    }
    // The evaluators already generated stay (a leaf's port can outlive the
    // census gap it closed).
    if let Ok(b) = fs::read(&p.natives) {
        for (ev, n) in generated_specs(&b, false) {
            wanted.entry(ev).or_insert_with(|| vec![n]);
        }
    }
    if let Ok(b) = fs::read(&p.guest) {
        for (ev, n) in generated_specs(&b, true) {
            wanted.entry(ev).or_insert_with(|| vec![n]);
        }
    }
    // An evaluator with a hand-written body elsewhere is not generated again.
    let mut hand_ported: HashSet<i64> = HashSet::new();
    if let Some(dir) = p.natives.parent() {
        for e in fs::read_dir(dir)?.flatten() {
            let fname = e.file_name().to_string_lossy().into_owned();
            if fname.ends_with(".rs") && e.path() != p.natives && e.path() != p.guest {
                if let Ok(b) = fs::read(e.path()) {
                    hand_ported.extend(spec_evaluators(&b));
                }
            }
        }
    }
    for e in &evals {
        let (a, n) = e.split_once('=').unwrap_or((e.as_str(), ""));
        let ev = num(a)?;
        let v = if !n.is_empty() {
            vec![n.to_string()]
        } else {
            names.get(&ev).map(|s| s.iter().cloned().collect()).unwrap_or_default()
        };
        wanted.insert(ev, v);
    }
    let mut dropped: HashSet<i64> = HashSet::new();
    for d in &drops {
        dropped.insert(num(d)?);
    }
    if let Ok(t) = fs::read_to_string(&p.dropped) {
        for line in t.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if !line.is_empty() {
                dropped.insert(num(line)?);
            }
        }
    }

    let mut rows: Vec<Row> = Vec::new();
    for (&ev, w) in &wanted {
        let Some(idx) = by_ev.get(&ev) else { continue };
        let e = &cat[idx[0]];
        let a = analyse(&disasm(&xbe_file, ev, 60)?)?;
        let names_of = if !w.is_empty() { w.clone() } else { names.get(&ev).map(|s| s.iter().cloned().collect()).unwrap_or_default() };
        rows.push(Row { a, ev, names: names_of, ret: e.ret.clone(), ps: e.ps.clone() });
    }
    // A leaf whose answer is not the leaf's has no mechanical body.
    for r in &mut rows {
        if matches!(r.a.shape, Shape::Leaf) && r.ret != "void" && r.a.answer.as_ref().map(V::tag) != Some("res") {
            r.a.shape = Shape::Other;
            r.a.why = "the answer is not the leaf's".to_string();
        }
    }

    let mut emit: Vec<&Row> = Vec::new();
    let mut guest: Vec<&Row> = Vec::new();
    let mut hand: Vec<(&Row, String)> = Vec::new();
    let mut pending: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    println!("{} evaluators\n", rows.len());
    for r in &rows {
        let label = r.label();
        match r.a.shape {
            Shape::Leaf => {
                let call = &r.a.calls[0];
                let leaf = call.to;
                if ported.contains_key(&leaf) && !dropped.contains(&r.ev) {
                    emit.push(r);
                    println!("emit        {label}  leaf {leaf:#x}");
                } else if hand_ported.contains(&r.ev) {
                    println!("hand-ported {label}  leaf {leaf:#x}");
                } else {
                    match guest_check(call, &r.ret, &r.ps, &r.a.answer, &xbe_file)? {
                        None => {
                            guest.push(r);
                            println!("guest-call  {label}  leaf {leaf:#x}");
                        }
                        Some(why) => {
                            pending.entry(leaf).or_default().push(label.clone());
                            println!("guest-leaf  {label}  leaf {leaf:#x}: {why}");
                            hand.push((r, why));
                        }
                    }
                }
            }
            Shape::Store => {
                println!("store       {label}  {} stores", r.a.stores);
                if !hand_ported.contains(&r.ev) {
                    hand.push((r, "stores".to_string()));
                }
            }
            Shape::Other => {
                println!("other       {label}  {}", r.a.why);
                if !hand_ported.contains(&r.ev) {
                    hand.push((r, r.a.why.clone()));
                }
            }
        }
    }
    println!();
    for (leaf, labels) in &pending {
        println!("leaf {leaf:#x}: {}: {}", labels.len(), labels.join("; "));
    }
    println!("\nhand-port:");
    for (r, why) in &hand {
        println!("  {:#x} {}: {why}", r.ev, r.short_names());
    }
    println!("\nreach: {} evaluators, {} emitted, {} guest calls, {} to hand-port", rows.len(), emit.len(), guest.len(), hand.len());
    if emit_files {
        write(&p, &emit, &ported)?;
        write_guest(&p, &guest, &xbe)?;
    }
    Ok(true)
}

// ---------------------------------------------------------------- guest calls
//
// An `unpack + one call` evaluator whose leaf has no Rust port is emitted as a
// guest call (`natives::guest_calls`): the body marshals the cells into the
// registers and stack words the evaluator loads, and names the call as a
// `SoundCall` the driver runs between segments. Only when nothing is left to
// guess: every input is an argument cell or a constant, the leaf reads no
// register the evaluator leaves unset, and the answer is void or the leaf's
// `eax`. The rest go on the hand-port list with the reason.

/// A cell as the Rust helper that reads it: `long(a[1])`, or a constant.
fn cell_expr(v: &V) -> Result<String> {
    match v {
        V::Const(n) => Ok(format!("{:#x}", (*n as u64) & 0xFFFF_FFFF)),
        V::Arg { off, w, signed } => {
            let f = match (*w, *signed) {
                (4, _) => "long",
                (2, false) => "word",
                (2, true) => "sword",
                (1, false) => "byte",
                (1, true) => "sbyte",
                _ => bail!("no cell reader for a {w}-byte cell"),
            };
            Ok(format!("{f}(a[{}])", off.div_euclid(4)))
        }
        v => bail!("{} is not a cell expression", v.repr()),
    }
}

fn layout_text(call: &Call) -> Result<String> {
    let short = |v: &V| -> Result<String> { Ok(cell_expr(v)?.replace("(a[", " a").replace("])", "")) };
    let mut stack = Vec::new();
    for v in call.stack.iter().rev() {
        stack.push(short(v)?);
    }
    let mut regs = Vec::new();
    for (r, v) in &call.regs {
        regs.push(format!("{r} {}", short(v)?));
    }
    let regs = regs.join(", ");
    let sep = if regs.is_empty() { String::new() } else { format!("; {regs}") };
    Ok(format!("`{:#x}({}{sep})`", call.to, stack.join(", ")))
}

/// `0x002a_2280`: eight hex digits in groups of four.
fn hexu(v: i64) -> String {
    let h = format!("{v:08x}");
    let groups: Vec<&str> = (0..h.len()).step_by(4).map(|i| &h[i..(i + 4).min(h.len())]).collect();
    format!("0x{}", groups.join("_"))
}

/// Drops a helper the file does not use: its doc lines and body.
fn drop_helper(mut t: String, helper: &str) -> String {
    let head = format!("fn {helper}(c: Cell) -> u32 {{\n");
    let mut from = 0;
    while let Some(rel) = t[from..].find(&head) {
        let f = from + rel;
        from = f + 1;
        // The doc lines just above, each `/// ...`, with a newline before the first.
        let mut pos = f;
        let mut docs = 0;
        while pos > 0 {
            let prev_end = pos - 1;
            let prev_start = t[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
            if t[prev_start..prev_end].starts_with("/// ") && prev_start > 0 {
                pos = prev_start;
                docs += 1;
            } else {
                break;
            }
        }
        if docs == 0 {
            continue;
        }
        // One line of body, then the closing brace.
        let after = &t[f + head.len()..];
        let Some(nl) = after.find('\n') else { continue };
        if !after[nl + 1..].starts_with("}\n") {
            continue;
        }
        let end = f + head.len() + nl + 1 + 2;
        t.replace_range(pos..end, "");
        from = pos;
    }
    t
}

fn write_guest(p: &Paths, rows: &[&Row], xbe: &Xbe) -> Result<()> {
    let mut out = String::new();
    out.push_str(&header("sim_script::natives::guest_calls"));
    out.push_str(
        "//! The one-call builtins whose leaf has no Rust port: each body loads the\n\
         //! argument cells into the registers and stack words its evaluator loads and\n\
         //! names the leaf as a [`SoundCall`], which the driver runs between segments\n\
         //! (`engine::hs_runtime::sound`). [`EVALUATORS`] keeps each evaluator's\n\
         //! marshal code, from the unpack's return to the leaf call, for the table test.\n\
         use super::sound::{SoundCall, SoundThen};\n\
         use super::{Body, Host, HostResult, Spec, VOID};\nuse hs::vm::Cell;\n\n",
    );
    let (mut specs, mut bodies, mut table) = (String::new(), String::new(), String::new());
    let mut fns: HashMap<String, usize> = HashMap::new();
    for a in rows {
        *fns.entry(snake(a.name()?)).or_default() += 1;
    }
    for a in rows {
        let call = &a.a.calls[0];
        let name = a.name()?;
        let fn_name = if fns[&snake(name)] == 1 { snake(name) } else { format!("{}_{:x}", snake(name), a.ev) };
        let then = if a.ret == "void" {
            "SoundThen::Void".to_string()
        } else if let Some(V::Res(Some(w))) = &a.a.answer {
            format!("SoundThen::EaxMask {{ mask: {:#x} }}", (1u64 << (8 * *w as u32)) - 1)
        } else {
            "SoundThen::Eax".to_string()
        };
        specs.push_str(&format!("    Spec::new({}, \"{name}\", {fn_name} as Body),\n", hexu(a.ev)));
        let mut lines: Vec<String> = vec![format!("    let mut c = SoundCall::new({}, {then});\n", hexu(call.to))];
        if !call.stack.is_empty() {
            let items: Result<Vec<String>> = call.stack.iter().rev().map(cell_expr).collect();
            lines.push(format!("    c.stack = vec![{}];\n", items?.join(", ")));
        }
        let mut xmm = Vec::new();
        for (r, v) in &call.regs {
            if let Some(n) = r.strip_prefix("xmm") {
                xmm.push(format!("({n}, {})", cell_expr(v)?));
            } else if r == "ecx" {
                lines.push(format!("    c.ecx = Some({});\n", cell_expr(v)?));
            } else {
                lines.push(format!("    c.{r} = {};\n", cell_expr(v)?));
            }
        }
        if !xmm.is_empty() {
            lines.push(format!("    c.xmm = vec![{}];\n", xmm.join(", ")));
        }
        if lines.len() == 1 {
            lines[0] = lines[0].replace("let mut c", "let c");
        }
        let uses_arg = call.stack.iter().chain(call.regs.iter().map(|(_, v)| v)).any(|v| matches!(v, V::Arg { .. }));
        let args = if uses_arg { "a" } else { "_" };
        bodies.push_str(&format!(
            "/// `{:#x}` `{name}`({}) -> {}: {}.\nfn {fn_name}(h: &mut dyn Host, {args}: &[Cell]) -> HostResult<Cell> {{\n{}    h.sound_call(c)?;\n    Ok(VOID)\n}}\n\n",
            a.ev,
            a.ps.join(", "),
            a.ret,
            layout_text(call)?,
            lines.concat()
        ));
        let end = call.site + 5;
        let code = xbe.read(a.a.start as u32, (end - a.a.start).max(0) as usize)?;
        let params: Vec<String> = a.ps.iter().map(|p| format!("\"{p}\"")).collect();
        let bytes: Vec<String> = code.iter().map(|b| format!("0x{b:02x}")).collect();
        table.push_str(&format!(
            "    Evaluator {{\n        evaluate: {},\n        params: &[{}],\n        ret: \"{}\",\n        start: {},\n        code: &[{}],\n    }},\n",
            hexu(a.ev),
            params.join(", "),
            a.ret,
            hexu(a.a.start),
            bytes.join(", ")
        ));
    }
    out.push_str(&format!("pub const SPECS: &[Spec] = &[\n{specs}];\n\n"));
    out.push_str(
        "/// One evaluator's facts: its parameters and answer from the builtin table\n\
         /// (`0x4744e0`), and its bytes from `start` to the end of the leaf call.\n\
         pub struct Evaluator {\n    pub evaluate: u32,\n    pub params: &'static [&'static str],\n\
         \x20   pub ret: &'static str,\n    pub start: u32,\n    pub code: &'static [u8],\n}\n\n",
    );
    out.push_str(&format!("pub const EVALUATORS: &[Evaluator] = &[\n{table}];\n\n"));
    out.push_str(
        "/// A cell as the dword `mov r32, [eax+n]` loads.\nfn long(c: Cell) -> u32 {\n    c.0\n}\n\n\
         /// A cell's low word, zero-extended (`movzx`, or `mov r16` into a cleared register).\n\
         fn word(c: Cell) -> u32 {\n    c.0 & 0xffff\n}\n\n\
         /// A cell's low word, sign-extended (`movsx r32, word`).\n\
         fn sword(c: Cell) -> u32 {\n    c.0 as u16 as i16 as i32 as u32\n}\n\n\
         /// A cell's low byte, zero-extended.\nfn byte(c: Cell) -> u32 {\n    c.0 & 0xff\n}\n\n\
         /// A cell's low byte, sign-extended (`movsx r32, byte`).\n\
         fn sbyte(c: Cell) -> u32 {\n    c.0 as u8 as i8 as i32 as u32\n}\n\n",
    );
    out.push_str(bodies.trim_end_matches('\n'));
    out.push('\n');
    let mut t = out;
    for helper in ["long", "word", "sword", "byte", "sbyte"] {
        if !t.contains(&format!("{helper}(a[")) {
            t = drop_helper(t, helper);
        }
    }
    while t.contains("\n\n\n") {
        t = t.replace("\n\n\n", "\n\n");
    }
    fs::write(&p.guest, t)?;
    Ok(())
}

// ---------------------------------------------------------------- the emitter

fn header(kind: &str) -> String {
    format!(
        "// GENERATED by `cargo xtask gen hs-gen` ({kind}); do not edit. Each evaluator's shape is read\n\
         // from its disassembly (docs/formats/hs/hs_vm.md, \"The generator\").\n"
    )
}

/// The leaf's inputs as (rust param type, expression over `args`). A leaf
/// two evaluators share (`custom_animation` and its loop) takes the constants
/// as parameters, which tell the evaluators apart.
fn args_of(call: &Call, shared: bool) -> Result<Vec<(Option<&'static str>, String)>> {
    let mut out = Vec::new();
    for v in leaf_signature(call) {
        match v {
            V::Const(n) => {
                let lit = if n < 0 { format!("-{:#x}", -n) } else { format!("{n:#x}") };
                out.push((if shared { Some("u32") } else { None }, lit));
            }
            V::Arg { off, w, .. } => {
                let i = off.div_euclid(4);
                let t = rust_of_width(w)?;
                let e = if w == 4 { format!("args[{i}].0") } else { format!("args[{i}].0 as {t}") };
                out.push((Some(t), e));
            }
            v => bail!("{} is not a leaf input", v.repr()),
        }
    }
    Ok(out)
}

fn write(p: &Paths, emit: &[&Row], ported: &BTreeMap<i64, &str>) -> Result<()> {
    let (natives, host, cases) = render(emit, ported)?;
    for f in [&p.natives, &p.host, &p.cases] {
        if let Some(d) = f.parent() {
            fs::create_dir_all(d)?;
        }
    }
    fs::write(&p.natives, natives)?;
    fs::write(&p.host, host)?;
    fs::write(&p.cases, cases)?;
    Ok(())
}

fn render(emit: &[&Row], ported: &BTreeMap<i64, &str>) -> Result<(String, String, String)> {
    let (mut methods, mut specs, mut bodies, mut host_impls, mut mocks, mut case_blocks) =
        (String::new(), String::new(), String::new(), String::new(), String::new(), String::new());
    let mut uses: HashMap<i64, usize> = HashMap::new();
    for a in emit {
        *uses.entry(a.a.calls[0].to).or_default() += 1;
    }
    let mut declared = HashSet::new();
    for a in emit {
        let call = &a.a.calls[0];
        let leaf = call.to;
        let fn_name = ported.get(&leaf).ok_or_else(|| anyhow!("no port for HS leaf {leaf:#010x}"))?;
        let name = a.name()?;
        let ins = args_of(call, uses[&leaf] > 1)?;
        let params = ins
            .iter()
            .enumerate()
            .filter_map(|(i, (t, _))| t.map(|t| format!("a{i}: {t}")))
            .collect::<Vec<_>>()
            .join(", ");
        let callargs = ins.iter().filter(|(t, _)| t.is_some()).map(|(_, e)| e.clone()).collect::<Vec<_>>().join(", ");
        let returns = a.ret != "void";
        let sig_ret = if returns { "HostResult<u32>" } else { "HostResult<()>" };
        let first = declared.insert(leaf);
        let comma = if params.is_empty() { "" } else { ", " };
        let ev = a.ev;
        if first {
            methods.push_str(&format!(
                "    /// The guest leaf `{leaf:#010x}` of `{name}` (`{ev:#010x}`).\n    fn {fn_name}(&mut self{comma}{params}) -> {sig_ret};\n"
            ));
        }
        let sn = snake(name);
        specs.push_str(&format!("    Spec::new({ev:#010x}, \"{name}\", {sn} as Body),\n"));
        let tail = if !returns {
            format!("    h.{fn_name}({callargs})?;\n    Ok(VOID)\n")
        } else {
            format!("    Ok(Cell(h.{fn_name}({callargs})?))\n")
        };
        let cells = if leaf_signature(call).iter().any(|v| matches!(v, V::Arg { .. })) { "args" } else { "_args" };
        bodies.push_str(&format!(
            "/// `{ev:#010x}` (`{name}`): the unpacked cells to the leaf `{leaf:#010x}`.\nfn {sn}(h: &mut dyn Host, {cells}: &[Cell]) -> HostResult<Cell> {{\n{tail}}}\n\n"
        ));
        let pnames: Vec<String> =
            ins.iter().enumerate().filter(|(_, (t, _))| t.is_some()).map(|(i, _)| format!("a{i}")).collect();
        if first {
            let passed: String = pnames.iter().map(|p| format!(", {p}")).collect();
            host_impls.push_str(&format!(
                "    fn {fn_name}(&mut self{comma}{params}) -> {sig_ret} {{\n        self.at(|m| super::leaves::{fn_name}(m{passed}))\n    }}\n"
            ));
            let ignore = if pnames.is_empty() { String::new() } else { format!("let _ = ({},);", pnames.join(", ")) };
            mocks.push_str(&format!(
                "    fn {fn_name}(&mut self{comma}{params}) -> {sig_ret} {{\n        {ignore}\n        unreachable!(\"the host's {fn_name} is run by the differential\")\n    }}\n"
            ));
        }
        let mut body = String::new();
        for r in case_rows(&a.ps) {
            body.push_str(&format!("    add({ev:#010x}, &[{}]);\n", r.join(", ")));
        }
        case_blocks.push_str(&format!("    // {name}\n{body}"));
    }
    let mut nat = header("sim_script::natives");
    nat.push_str("use super::{Body, Host, HostResult, Spec, VOID};\nuse hs::vm::Cell;\n\n");
    nat.push_str(&format!(
        "/// The leaves of the generated builtins: one method each, over guest memory in the engine.\npub trait GeneratedHost {{\n{methods}}}\n\n"
    ));
    nat.push_str(&format!("pub const SPECS: &[Spec] = &[\n{specs}];\n\n"));
    nat.push_str(&bodies);
    nat.push_str(&format!("#[cfg(test)]\nimpl GeneratedHost for super::tests::Mock {{\n{mocks}}}\n"));
    let host = format!(
        "{}use super::GuestHost;\nuse sim_script::natives::{{HostResult, generated::GeneratedHost}};\n\nimpl GeneratedHost for GuestHost<'_> {{\n{host_impls}}}\n",
        header("engine host")
    );
    let cases = format!(
        "{}use super::{{Case, World}};\n\n/// The generated evaluators over their argument sets.\npub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {{\n    let _ = w;\n    let mut add = |evaluate: u32, arguments: &[u32]| {{\n        cases.push(Case {{ evaluate, arguments: arguments.to_vec(), game, pokes: Vec::new() }})\n    }};\n{case_blocks}}}\n",
        header("differential cases")
    );
    Ok((nat, host, cases))
}

#[cfg(test)]
mod tests {
    use super::*;

    const POWER: &str = "/// HS leaf `0x00107190(value, device)`\npub fn leaf_device_set_power() {}\n";

    #[test]
    fn ports_are_keyed_by_target_independent_of_source_order() {
        let camera = "    /// HS leaf `0x00155a30(on)`\n    /// A second line.\n    pub fn leaf_director_script_camera(\n) {}\n";
        let a = format!("{camera}{POWER}");
        let b = format!("{POWER}{camera}");
        let ports = ported_leaves(&a).unwrap();
        assert_eq!(ports, ported_leaves(&b).unwrap());
        assert_eq!(ports[&0x00107190], "leaf_device_set_power");
        assert_eq!(ports[&0x00155a30], "leaf_director_script_camera");
    }

    #[test]
    fn bad_metadata_cannot_silently_turn_a_port_into_a_guest_call() {
        for invalid in [
            "/// HS leaf `0x1234()`\npub fn leaf_short() {}",
            "/// HS leaf `0x001071900()`\npub fn leaf_long() {}",
            "/// HS leaf `0x001071xz()`\npub fn leaf_bad() {}",
            "/// HS leaf `0x00000000()`\npub fn leaf_null() {}",
            "/// HS leaf `0x00107140()`\npub fn leaf_123() {}",
            "/// HS leaf `0x00107140()`\nfn helper() {}",
            "/// HS leaf `0x00107140()`",
            "pub fn leaf_missing() {}",
        ] {
            assert!(ported_leaves(&format!("{POWER}{invalid}")).is_err(), "{invalid}");
        }
        assert!(ported_leaves("").is_err());
    }

    #[test]
    fn both_the_address_and_the_exported_name_must_be_unique() {
        for duplicate in [
            POWER.replace("set_power", "other"),
            POWER.replace("00107190", "00107140"),
            format!("/// HS leaf `0x00107140()`\n{POWER}"),
        ] {
            assert!(ported_leaves(&format!("{POWER}{duplicate}")).is_err(), "{duplicate}");
        }
    }

    #[test]
    fn shared_leaf_keeps_both_evaluator_keys_and_their_distinct_constants() {
        let ports = ported_leaves("/// HS leaf `0x0011b520(looped)`\npub fn leaf_start_animation() {}").unwrap();
        // Keep only the input that differs between the two evaluators.
        let row = |ev, name: &str, looped| Row {
            ev,
            names: vec![name.to_owned()],
            ret: "boolean".into(),
            ps: vec![],
            a: Analysis {
                shape: Shape::Leaf,
                calls: vec![Call { to: 0x0011b520, stack: vec![V::Const(looped)], regs: vec![], site: 0 }],
                why: String::new(),
                stores: 0,
                answer: Some(V::Res(None)),
                start: ev,
            },
        };
        let single = row(0x002a3520, "custom_animation", 0);
        let looped = row(0x002a3590, "custom_animation_loop", 1);
        let (natives, host, cases) = render(&[&single, &looped], &ports).unwrap();
        assert_eq!(natives.matches("_args: &[Cell]").count(), 2);
        assert_eq!(host.matches("fn leaf_start_animation(").count(), 1);
        assert!(host.contains("super::leaves::leaf_start_animation(m, a0)"));
        for (addr, arg) in [("0x002a3520", "0x0"), ("0x002a3590", "0x1")] {
            assert!(natives.contains(&format!("Spec::new({addr},")));
            assert!(natives.contains(&format!("h.leaf_start_animation({arg})")));
            assert!(cases.contains(&format!("add({addr},")));
        }
        assert!(render(&[&single], &BTreeMap::new()).is_err());
    }
}
