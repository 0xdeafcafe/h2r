//! Attribute every sample of an `H2_PROFILE` run to a code family.
//!
//! The method is in docs/live/sim-bench/sim-attribution.md. Inputs are all
//! local; it prints plain-text tables and never builds or runs the game.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};

use super::owner_map::owner;

const USAGE: &str = "\
Attribute every sample of an H2_PROFILE run to a code family.

  cargo xtask probe attribute --xbe FILE --functions FILE --profile DIR --work DIR
                              [--objdump PATH] [--ms MS] [--log FILE]

  --xbe        your own default.xbe (read only; a scratch ELF and its
               disassembly go under --work, never into the repository)
  --functions  the list written by `h2 analyze --functions FILE`
  --profile    a profile directory holding profile.folded
  --work       scratch directory (created; reused as a cache, graph.txt)
  --objdump    llvm-objdump (default: llvm-objdump on PATH)
  --ms         the unprofiled ms/tick of the same case, to print ms columns
  --log        the run's stderr log, to read hooked points from its
               `feature plan:` lines (optional)

The method is in docs/live/sim-bench/sim-attribution.md. It prints plain-text
tables. Nothing here builds or runs the game.
";

const TEXT_LO: u32 = 0x12000;
const SHARED: &[&str] = &["math", "crt", "data", "func"];
const SERVICE: &[&str] = &["math", "crt", "data", "func", "coll", "anim", "cache", "model"];
const RAY: &[u32] = &[0x244980, 0x2DF720, 0x301800, 0x3009E0];
const POSE: &[u32] = &[0xBD090, 0xBD970, 0xBDB60, 0xBDC40, 0xBDEF0, 0xB8D30, 0xB8CA0, 0xBA160, 0x109050];
/// Object type descriptors (engine-map.md).
const TYPE_TABLE: u32 = 0x468630;
/// Object, unit.
const TYPE_BASES: [u32; 2] = [0x4678E8, 0x4679B0];
const HAVOK_STAGES: &[(&str, &[u32])] = &[
    ("ray cast (float MOPP)", RAY),
    ("MOPP box query", &[0x2DF640, 0x300150, 0x2FF8B0, 0x2FFF90, 0x1EEA50]),
    ("solver and integrate", &[0x31C100, 0x31C940, 0x31F620, 0x31BDF0, 0x316A20]),
    ("BV-tree and weld agent", &[0x2FA2F0, 0x2FA64E, 0x2FAA60, 0x302EB0, 0x2FA0D0, 0x2FD260, 0x2FD8A0]),
    (
        "convex agents",
        &[0x2DAF70, 0x2EE610, 0x2EE8B0, 0x3048A0, 0x308590, 0x303360, 0x2DA4D0, 0x2E96A0, 0x2E9360, 0x2DBE10, 0x2E0350],
    ),
    ("broadphase and collide driver", &[0x3175E0, 0x317950, 0x317D30]),
    ("structure shape callbacks", &[0x1EDD00, 0x1EDF50, 0x1EE350, 0x1EF3E0, 0x1EF950, 0x1EFF40]),
    (
        "character physics",
        &[0x1F19C0, 0x1F2250, 0x1F0450, 0x1E55D0, 0x1F0870, 0x1F1EE0, 0x1F2A80, 0x1E5BB0, 0x1E6120],
    ),
];
/// The roots of sim-budget.md's three-call census, to show where its
/// "Unreached" and "Multiple" rows go.
const OLD_GROUPS: &[(&str, &str)] = &[
    ("Physics / collision", "1c3d30 1697c0 1de630 14a280 2fa2f0 2ee610 2e96a0 300150 301800"),
    ("Objects / units", "b6f10 b7060 b7150 bc470 bd090 c6b30 b8d30 bb050 108d90"),
    ("Animation", "1c6f60 1dd9d0 2798a0 28c470 28c530 28c9e0 1236f0"),
    ("Players / game mode / weapons", "14d3a0 14d8b0 15c150 15ca10 104150 d9640 1870a0"),
    ("Effects / particles / lights", "c1400 17a8a0 247140 249170 176e40 173ba0"),
    ("Sound", "125b40 127400 1293f0 2195f0 221a70"),
    ("Camera / first person", "1554b0 16f280 23c110 165dc1"),
    ("AI / scripts", "1c83c0 209310"),
    ("HUD / UI", "1479c3 147af1"),
    ("Network / sim replication", "8df50 8dfc0 682e0"),
    ("Render", "223240 2234e0 2b5d0 2b790"),
];
const OLD_EXTRA: &[(u32, &[u32])] = &[
    (0xBC470, &[0x108C60]),
    (0x108C60, &[0xC6B30]),
    (0xC6B30, &[0xC60C0]),
    (0xBDB60, &[0x109050]),
    (0x109050, &[0x112070]),
    (0xBAB40, &[0x108D90]),
    (0x108D90, &[0xBCC20]),
];
const OTHER_PHASE: &str = "x cache, main loop, render";
const COLLISION_PHASE: &str = "2 collision+queries";
const ANIM_PHASE: &str = "1 anim+pose";

/// The rewrite phase of an owner-map family; `None` for any family the table
/// does not name exactly (the `ai.*` layers included).
fn phase_of(family: &str) -> Option<&'static str> {
    let p = match family {
        "anim" | "model" | "fp" => ANIM_PHASE,
        "coll" => COLLISION_PHASE,
        "sound" => "4 sound",
        "fx" => "6 effects",
        "havok" | "havok_glue" => "5 havok",
        "net" => "8 net",
        "ai" | "hs" => "9 ai+hs",
        "obj" | "unit" | "biped" | "veh" | "weap" | "dev" | "dmg" | "light" | "func" => "3 objects+types",
        "players" | "camera" | "ui" | "input" | "gameeng" => "7 seats+rules",
        _ => return None,
    };
    Some(p)
}

fn is_havok(family: &str) -> bool {
    family == "havok" || family == "havok_glue"
}

// ---- ordered counters ---------------------------------------------------

/// A float count per key that remembers the order keys first appeared in, as
/// Python's `Counter` does. Integer counts are held as floats too.
#[derive(Default, Clone)]
struct Tally {
    keys: Vec<String>,
    vals: Vec<f64>,
    idx: HashMap<String, usize>,
}

impl Tally {
    fn add(&mut self, key: &str, v: f64) {
        if let Some(i) = self.idx.get(key) {
            self.vals[*i] += v;
        } else {
            self.idx.insert(key.to_string(), self.keys.len());
            self.keys.push(key.to_string());
            self.vals.push(v);
        }
    }

    fn get(&self, key: &str) -> f64 {
        match self.idx.get(key) {
            Some(i) => self.vals[*i],
            None => 0.0,
        }
    }

    fn items(&self) -> Vec<(String, f64)> {
        self.keys.iter().cloned().zip(self.vals.iter().copied()).collect()
    }

    fn sum(&self) -> f64 {
        self.vals.iter().sum()
    }

    /// Largest first, ties in first-seen order; `n` of them.
    fn most_common(&self, n: usize) -> Vec<(String, f64)> {
        let mut v = self.items();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(n);
        v
    }
}

fn single(key: &str) -> Tally {
    let mut t = Tally::default();
    t.add(key, 1.0);
    t
}

/// Seven counts per name: the six kinds and the acquire samples.
#[derive(Default)]
struct Rows {
    keys: Vec<String>,
    vals: Vec<[f64; 7]>,
    idx: HashMap<String, usize>,
}

impl Rows {
    fn add(&mut self, name: &str, col: usize, v: f64) {
        let i = match self.idx.get(name) {
            Some(i) => *i,
            None => {
                self.idx.insert(name.to_string(), self.keys.len());
                self.keys.push(name.to_string());
                self.vals.push([0.0; 7]);
                self.keys.len() - 1
            }
        };
        self.vals[i][col] += v;
    }

    fn acq_total(&self) -> f64 {
        let t: f64 = self.vals.iter().map(|r| r[ACQ]).sum();
        if t == 0.0 { 1.0 } else { t }
    }
}

const KINDS: [&str; 6] = ["own", "mem", "direct", "sse", "x87", "abi"];
const ACQ: usize = 6;

fn kind_index(kind: &str) -> usize {
    KINDS.iter().position(|k| *k == kind).unwrap_or(5)
}

// ---- the image ----------------------------------------------------------

struct Image {
    data: Vec<u8>,
    sections: Vec<xbe::Section>,
}

fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn le16(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

impl Image {
    fn open(path: &str) -> Result<Image> {
        let data = fs::read(path).with_context(|| format!("reading {path}"))?;
        let sections = {
            let x = xbe::Xbe::parse(&data).with_context(|| format!("parsing {path} as an XBE"))?;
            x.sections.clone()
        };
        Ok(Image { data, sections })
    }

    fn u32_at(&self, va: u32) -> Option<u32> {
        for s in &self.sections {
            if s.va <= va && (va as u64) < s.va as u64 + (s.raw_size as u64).saturating_sub(3) {
                let at = s.raw_addr as usize + (va - s.va) as usize;
                let b = self.data.get(at..at + 4)?;
                return Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            }
        }
        None
    }

    /// A scratch ELF32 holding .text at its guest address, for objdump.
    fn write_elf(&self, out: &Path) -> Result<(u32, u32)> {
        let Some(s) = self.sections.first() else {
            bail!("the XBE has no sections");
        };
        if s.name != ".text" || s.va != TEXT_LO {
            bail!("first section is {} at {:#x}, not .text at {TEXT_LO:#x}", s.name, s.va);
        }
        let raw = s.raw_addr as usize;
        let rsize = s.raw_size as usize;
        let vsize = s.vsize as usize;
        let mut body: Vec<u8> = self.data.get(raw..raw + rsize).ok_or_else(|| anyhow!("the .text section is cut off"))?.to_vec();
        body.resize(vsize, 0);
        let names: &[u8] = b"\0.text\0.shstrtab\0";
        let off: u32 = 0x34;
        let body_len = body.len() as u32;
        let mut sh: Vec<u8> = vec![0u8; 40];
        for v in [1u32, 1, 6, s.va, off, body_len, 0, 0, 16, 0] {
            sh.extend_from_slice(&le32(v));
        }
        for v in [7u32, 3, 0, 0, off + body_len, names.len() as u32, 0, 0, 1, 0] {
            sh.extend_from_slice(&le32(v));
        }
        let mut eh: Vec<u8> = vec![0x7f, b'E', b'L', b'F', 1, 1, 1];
        eh.extend_from_slice(&[0u8; 9]);
        eh.extend_from_slice(&le16(1));
        eh.extend_from_slice(&le16(3));
        eh.extend_from_slice(&le32(1));
        eh.extend_from_slice(&le32(0));
        eh.extend_from_slice(&le32(0));
        eh.extend_from_slice(&le32(off + body_len + names.len() as u32));
        eh.extend_from_slice(&le32(0));
        for v in [0x34u16, 0, 0, 40, 3, 2] {
            eh.extend_from_slice(&le16(v));
        }
        let mut file: Vec<u8> = eh;
        file.extend_from_slice(&body);
        file.extend_from_slice(names);
        file.extend_from_slice(&sh);
        fs::write(out, file).with_context(|| format!("writing {}", out.display()))?;
        Ok((s.va, s.va + s.vsize))
    }
}

/// One `address: mnemonic operands` line of objdump's listing.
fn parse_insn(line: &str) -> Option<(u32, String, String)> {
    let t = line.trim_start();
    let hex_len = t.chars().take_while(|c| matches!(c, '0'..='9' | 'a'..='f')).count();
    if hex_len == 0 {
        return None;
    }
    let rest = t[hex_len..].strip_prefix(':')?;
    let body = rest.trim_start();
    if body.len() == rest.len() || body.is_empty() {
        return None;
    }
    let addr = u32::from_str_radix(&t[..hex_len], 16).ok()?;
    let mn_len = body.find(char::is_whitespace).unwrap_or(body.len());
    let mnemonic = &body[..mn_len];
    let operands = body[mn_len..].trim_start();
    Some((addr, mnemonic.to_string(), operands.to_string()))
}

/// The address in a `0x1234 <label>` operand.
fn target_of(op: &str) -> Option<u32> {
    let rest = op.strip_prefix("0x")?;
    let n = rest.chars().take_while(|c| matches!(c, '0'..='9' | 'a'..='f')).count();
    if n == 0 || !rest[n..].starts_with(" <") {
        return None;
    }
    u32::from_str_radix(&rest[..n], 16).ok()
}

fn disassemble(objdump: &str, elf: &Path, range: Option<(u32, u32)>) -> Result<BTreeMap<u32, (String, String)>> {
    let mut cmd = Command::new(objdump);
    cmd.args(["-d", "--no-show-raw-insn", "--x86-asm-syntax=intel", "-j", ".text"]);
    if let Some((lo, hi)) = range {
        cmd.arg(format!("--start-address={lo}"));
        cmd.arg(format!("--stop-address={hi}"));
    }
    cmd.arg(elf);
    let out = cmd.output().with_context(|| format!("running {objdump}"))?;
    if !out.status.success() {
        bail!("{objdump} failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut insns: BTreeMap<u32, (String, String)> = BTreeMap::new();
    for line in text.split('\n') {
        if let Some((a, mn, op)) = parse_insn(line) {
            let inside = match range {
                Some((lo, hi)) => lo <= a && a < hi,
                None => true,
            };
            if inside {
                insns.insert(a, (mn, op));
            }
        }
    }
    Ok(insns)
}

/// Static edges of .text: direct calls, jumps that leave a function,
/// indirect call sites, and code pointers held in data.
#[derive(Default)]
struct Graph {
    starts: Vec<u32>,
    calls: BTreeMap<u32, BTreeMap<u32, u64>>,
    jumps: BTreeMap<u32, BTreeMap<u32, u64>>,
    icalls: BTreeMap<u32, Vec<String>>,
    call_sites: BTreeMap<u32, u64>,
    taken: BTreeSet<u32>,
    type_callbacks: BTreeSet<u32>,
}

impl Graph {
    fn build(image: &Image, functions: &[u32], work: &Path, objdump: &str) -> Result<Graph> {
        let cache = work.join("graph.txt");
        if cache.exists() {
            return Graph::load(&cache);
        }
        let elf = work.join("text.elf");
        let (lo, hi) = image.write_elf(&elf)?;
        let mut g = Graph::default();
        let mut starts: Vec<u32> = functions.iter().copied().filter(|a| lo <= *a && *a < hi).collect();
        starts.sort_unstable();
        starts.dedup();
        g.starts = starts;
        let mut insns = disassemble(objdump, &elf, None)?;
        // A linear sweep loses its place after data in code (jump tables).
        // Decode again from every function start it missed.
        let missed: Vec<u32> = g.starts.iter().copied().filter(|s| !insns.contains_key(s)).collect();
        for b in missed {
            let i = g.starts.partition_point(|s| *s <= b);
            let end = if i < g.starts.len() { g.starts[i] } else { hi };
            let from = b.saturating_sub(15);
            let stale: Vec<u32> = insns.range(from..end).map(|(a, _)| *a).collect();
            for a in stale {
                insns.remove(&a);
            }
            let more = disassemble(objdump, &elf, Some((b, end)))?;
            for (a, v) in more {
                insns.insert(a, v);
            }
        }
        for (a, (mn, op)) in &insns {
            let f = g.function(*a);
            if mn == "call" {
                if let Some(t) = target_of(op) {
                    if let Some(f) = f {
                        *g.calls.entry(f).or_default().entry(t).or_insert(0) += 1;
                    }
                    *g.call_sites.entry(t).or_insert(0) += 1;
                } else if let Some(f) = f {
                    g.icalls.entry(f).or_default().push(op.clone());
                }
            } else if mn.starts_with('j') {
                if let Some(t) = target_of(op) {
                    if let Some(f) = f {
                        if g.function(t) != Some(f) {
                            *g.jumps.entry(f).or_default().entry(t).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        let known: HashSet<u32> = g.starts.iter().copied().collect();
        for s in &image.sections {
            if s.name == ".rdata" || s.name == ".data" {
                let raw = s.raw_addr as usize;
                let n = s.raw_size as usize;
                let Some(bytes) = image.data.get(raw..raw + n) else {
                    continue;
                };
                let mut o = 0usize;
                while o + 4 <= bytes.len() {
                    let x = u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
                    if known.contains(&x) {
                        g.taken.insert(x);
                    }
                    o += 4;
                }
            }
        }
        let mut tables: Vec<u32> = Vec::new();
        for i in 0..13u32 {
            tables.push(image.u32_at(TYPE_TABLE + 4 * i).unwrap_or(0));
        }
        tables.extend_from_slice(&TYPE_BASES);
        for d in tables {
            if d == 0 {
                continue;
            }
            let mut off = 8u32;
            while off < 0x90 {
                if let Some(x) = image.u32_at(d.wrapping_add(off)) {
                    if known.contains(&x) {
                        g.type_callbacks.insert(x);
                    }
                }
                off += 4;
            }
        }
        g.save(&cache)?;
        Ok(g)
    }

    /// The function containing `a`: the last start at or below it.
    fn function(&self, a: u32) -> Option<u32> {
        let i = self.starts.partition_point(|s| *s <= a);
        if i == 0 { None } else { Some(self.starts[i - 1]) }
    }

    fn out_edges(&self, f: u32) -> Vec<u32> {
        let mut v: Vec<u32> = Vec::new();
        if let Some(m) = self.calls.get(&f) {
            v.extend(m.keys().copied());
        }
        if let Some(m) = self.jumps.get(&f) {
            v.extend(m.keys().copied());
        }
        v
    }

    /// The cache is one line per fact: `start A`, `call F T N`, `jump F T N`,
    /// `icall F operand`, `site T N`, `taken A`, `tcb A` (hex addresses).
    fn save(&self, path: &Path) -> Result<()> {
        let mut s = String::new();
        for a in &self.starts {
            s.push_str(&format!("start {a:x}\n"));
        }
        for (f, m) in &self.calls {
            for (t, n) in m {
                s.push_str(&format!("call {f:x} {t:x} {n}\n"));
            }
        }
        for (f, m) in &self.jumps {
            for (t, n) in m {
                s.push_str(&format!("jump {f:x} {t:x} {n}\n"));
            }
        }
        for (f, v) in &self.icalls {
            for op in v {
                s.push_str(&format!("icall {f:x} {op}\n"));
            }
        }
        for (t, n) in &self.call_sites {
            s.push_str(&format!("site {t:x} {n}\n"));
        }
        for a in &self.taken {
            s.push_str(&format!("taken {a:x}\n"));
        }
        for a in &self.type_callbacks {
            s.push_str(&format!("tcb {a:x}\n"));
        }
        fs::write(path, s).with_context(|| format!("writing {}", path.display()))
    }

    fn load(path: &Path) -> Result<Graph> {
        let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut g = Graph::default();
        let hex = |s: &str| -> Result<u32> { u32::from_str_radix(s, 16).map_err(|_| anyhow!("bad address {s} in {}", path.display())) };
        for line in text.lines() {
            let mut it = line.splitn(4, ' ');
            let tag = it.next().unwrap_or("");
            let a = it.next().unwrap_or("");
            match tag {
                "start" => g.starts.push(hex(a)?),
                "call" | "jump" => {
                    let t = hex(it.next().unwrap_or(""))?;
                    let n: u64 = it.next().unwrap_or("0").parse().unwrap_or(0);
                    let m = if tag == "call" { &mut g.calls } else { &mut g.jumps };
                    m.entry(hex(a)?).or_default().insert(t, n);
                }
                "icall" => {
                    // the operand is the rest of the line after `icall F `
                    let prefix = format!("icall {a} ");
                    let op = line.strip_prefix(prefix.as_str()).unwrap_or("");
                    g.icalls.entry(hex(a)?).or_default().push(op.to_string());
                }
                "site" => {
                    let n: u64 = it.next().unwrap_or("0").parse().unwrap_or(0);
                    g.call_sites.insert(hex(a)?, n);
                }
                "taken" => {
                    g.taken.insert(hex(a)?);
                }
                "tcb" => {
                    g.type_callbacks.insert(hex(a)?);
                }
                _ => {}
            }
        }
        Ok(g)
    }
}

// ---- the profile --------------------------------------------------------

/// crates/tools/perf/src/symbolize.rs `Category::of_symbol`.
fn category(name: &str) -> Option<&'static str> {
    if name.starts_with("guest 0x") || name.starts_with("@0x") {
        return Some("guest");
    }
    let mut n = name.trim_start_matches(['<', '&', '_', ' ']);
    if let Some(rest) = n.strip_prefix("mut ") {
        n = rest;
    }
    if n.starts_with("h2fn_") {
        return Some("guest");
    }
    if n.contains("fallback::") || n.starts_with("ir::interp") {
        return Some("fallback");
    }
    if n.starts_with("kernel::") {
        return Some("kernel");
    }
    if n.starts_with("d3d::") {
        return Some("d3d");
    }
    let gfx = ["gfx::", "wgpu", "naga::", "metal::", "objc"];
    if gfx.iter().any(|p| n.starts_with(p)) || n.contains("MTL") || n.contains("AGX") {
        return Some("gfx");
    }
    let rt = ["runtime::", "h2abi_", "h2shim_", "h2x87", "x87::", "simd::", "h2bridge", "h2boot_"];
    if rt.iter().any(|p| n.starts_with(p)) {
        return Some("runtime");
    }
    let hle = ["xapi::", "dsound::", "bink_hle::", "audio::", "wma::", "movies::"];
    if hle.iter().any(|p| n.starts_with(p)) {
        return Some("hle");
    }
    None
}

struct Stack {
    frames: Vec<String>,
    n: f64,
    cat: &'static str,
    guest: Vec<u32>,
}

fn parse_hex(s: &str) -> Result<u32> {
    let t = s.trim().trim_start_matches("0x");
    u32::from_str_radix(t, 16).map_err(|_| anyhow!("not a hex address: {s}"))
}

fn load_profile(dir: &str) -> Result<Vec<Stack>> {
    let path = Path::new(dir).join("profile.folded");
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut stacks: Vec<Stack> = Vec::new();
    for line in text.lines() {
        let Some((stack, n)) = line.rsplit_once(' ') else {
            continue;
        };
        let frames: Vec<String> = stack.split(';').map(|s| s.to_string()).collect();
        let mut cat: &'static str = "other";
        for f in frames.iter().rev() {
            if let Some(c) = category(f) {
                cat = c;
                break;
            }
        }
        let mut guest: Vec<u32> = Vec::new();
        for f in &frames {
            if let Some(h) = f.strip_prefix("guest ") {
                guest.push(parse_hex(h)?);
            }
        }
        let n: f64 = n.trim().parse::<u64>().map_err(|_| anyhow!("bad sample count in {line}"))? as f64;
        stacks.push(Stack { frames, n, cat, guest });
    }
    Ok(stacks)
}

/// What a sample with a guest frame was doing.
fn kind(frames: &[String], cat: &str) -> String {
    let leaf = frames.last().map(|s| s.as_str()).unwrap_or("");
    if cat == "guest" {
        if leaf.starts_with("guest") || leaf.starts_with('@') {
            return "own".to_string();
        }
        if leaf.starts_with("h2_direct") {
            return "direct".to_string();
        }
        if leaf.starts_with("h2sn_") || leaf.starts_with("h2s_") || leaf.starts_with("h2i_") {
            return "sse".to_string();
        }
        return "mem".to_string();
    }
    if cat == "runtime" {
        let from = frames.len().saturating_sub(4);
        let tail = frames[from..].join(" ");
        return if tail.contains("x87") { "x87".to_string() } else { "abi".to_string() };
    }
    cat.to_string()
}

/// A sample with no guest frame.
fn host_class(frames: &[String]) -> String {
    let j = frames.join(" ");
    let has = |s: &str| j.contains(s);
    if has("bots::") || has("bot_glue") || has("sim_glue::Metered") {
        return "bots brain (Rust, inside a hook)".to_string();
    }
    if has("dsound_glue::advance") || has("advance_audio") {
        return "audio clock advance".to_string();
    }
    if has("sync_input") || has("service_input") || has("InputManager") {
        return "XAPI input sync".to_string();
    }
    if has("sim_glue") || has("sim::") || has("sim_bench::") || has("telemetry") {
        return "sim metrics and telemetry".to_string();
    }
    if has("file_call") || has("vfs::") {
        return "kernel file I/O".to_string();
    }
    if has("dsound::") || has("audio::") {
        return "DirectSound HLE calls".to_string();
    }
    if has("xapi::") || has("d3d::") {
        return "other HLE calls".to_string();
    }
    if has("hooks::") || has("sim_bridge::") || has("render_bridge::") || has("h1_runtime::") {
        return "other feature hooks".to_string();
    }
    if has("kernel::Kernel") || has("kernel::Core") || has("install_inner") {
        return "kernel export calls".to_string();
    }
    if has("run_on_dpc_stack") && !has("run_from") {
        return "runner: scheduler".to_string();
    }
    for f in frames.iter().rev() {
        if f.starts_with("<runtime::") || f.starts_with("runtime::") || f.starts_with("<kernel::threads") {
            let clean: String = f.chars().filter(|c| *c != '<' && *c != '>').take(44).collect();
            return format!("runner: {clean}");
        }
    }
    "other host".to_string()
}

// ---- who drove a stack --------------------------------------------------

/// A parent in the walk: a guest function or the type-table pseudo caller.
enum Node {
    Addr(u32),
    Name(&'static str),
}

struct Attribution<'a> {
    g: &'a Graph,
    parents: HashMap<u32, Vec<(u32, f64)>>,
    incl: HashMap<u32, f64>,
    callers: BTreeMap<u32, BTreeSet<u32>>,
    memo: HashMap<(u32, String), Tally>,
}

impl<'a> Attribution<'a> {
    fn new(g: &'a Graph, stacks: &[Stack]) -> Attribution<'a> {
        let mut parents: HashMap<u32, Vec<(u32, f64)>> = HashMap::new();
        let mut incl: HashMap<u32, f64> = HashMap::new();
        for s in stacks {
            for (i, a) in s.guest.iter().enumerate() {
                if i > 0 {
                    let list = parents.entry(*a).or_default();
                    let p = s.guest[i - 1];
                    match list.iter_mut().find(|e| e.0 == p) {
                        Some(e) => e.1 += s.n,
                        None => list.push((p, s.n)),
                    }
                }
            }
            let uniq: BTreeSet<u32> = s.guest.iter().copied().collect();
            for a in uniq {
                *incl.entry(a).or_insert(0.0) += s.n;
            }
        }
        let mut callers: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        let mut froms: BTreeSet<u32> = BTreeSet::new();
        froms.extend(g.calls.keys().copied());
        froms.extend(g.jumps.keys().copied());
        for f in froms {
            for t in g.out_edges(f) {
                callers.entry(t).or_default().insert(f);
            }
        }
        Attribution { g, parents, incl, callers, memo: HashMap::new() }
    }

    fn parents_of(&self, f: u32) -> Vec<(Node, f64)> {
        let mut seen: Vec<(Node, f64)> = Vec::new();
        let mut total = 0.0f64;
        if let Some(list) = self.parents.get(&f) {
            for (q, n) in list {
                if *q != f {
                    seen.push((Node::Addr(*q), *n));
                    total += *n;
                }
            }
        }
        if total >= 3.0 {
            return seen;
        }
        if self.g.type_callbacks.contains(&f) {
            return vec![(Node::Name("obj"), 1.0)];
        }
        let mut out: Vec<(Node, f64)> = Vec::new();
        if let Some(cs) = self.callers.get(&f) {
            for q in cs {
                if *q != f {
                    let n = self.incl.get(q).copied().unwrap_or(0.0);
                    out.push((Node::Addr(*q), if n < 1.0 { 1.0 } else { n }));
                }
            }
        }
        out
    }

    fn dist(&self, f: &Node, through: &[&str], depth: u32, seen: &mut Vec<u32>) -> Tally {
        let a = match f {
            Node::Name(s) => return single(s),
            Node::Addr(a) => *a,
        };
        let o = owner(a).0;
        if !through.contains(&o) {
            return single(o);
        }
        if depth > 10 || seen.contains(&a) {
            return single("?");
        }
        let p = self.parents_of(a);
        if p.is_empty() {
            return single(if SHARED.contains(&o) { "?" } else { "self" });
        }
        let total: f64 = p.iter().map(|e| e.1).sum();
        let mut out = Tally::default();
        seen.push(a);
        for (q, n) in &p {
            let d = self.dist(q, through, depth + 1, seen);
            for (k, v) in d.items() {
                out.add(&k, v * n / total);
            }
        }
        seen.pop();
        out
    }

    /// The nearest family outside `through` that called into this stack. A
    /// visible ancestor decides; when the trampoline hid them, the function's
    /// own observed callers do, then its static callers.
    fn driver(&mut self, guest: &[u32], through: &[&str]) -> Tally {
        for a in guest.iter().rev() {
            let o = owner(*a).0;
            if !through.contains(&o) {
                return single(o);
            }
        }
        let mut sorted: Vec<&str> = through.to_vec();
        sorted.sort_unstable();
        let key = (guest[0], sorted.join(","));
        if let Some(t) = self.memo.get(&key) {
            return t.clone();
        }
        let mut seen: Vec<u32> = Vec::new();
        let d = self.dist(&Node::Addr(guest[0]), through, 0, &mut seen);
        self.memo.insert(key, d.clone());
        d
    }

    fn phase(&mut self, guest: &[u32]) -> Tally {
        fn one(f: u32) -> &'static str {
            let o = owner(f).0;
            if o == "unit" && (0x10DC70..0x115000).contains(&f) {
                return ANIM_PHASE;
            }
            if o == "obj" && POSE.contains(&f) {
                return ANIM_PHASE;
            }
            if f == 0xB89B0 {
                return COLLISION_PHASE;
            }
            phase_of(o).unwrap_or(OTHER_PHASE)
        }
        let last = guest[guest.len() - 1];
        let o = owner(last).0;
        let ray = guest.iter().any(|a| RAY.contains(a));
        if is_havok(o) && ray {
            return single(COLLISION_PHASE);
        }
        if !SHARED.contains(&o) {
            return single(one(last));
        }
        for a in guest.iter().rev() {
            let oa = owner(*a).0;
            if !SHARED.contains(&oa) {
                if is_havok(oa) && ray {
                    return single(COLLISION_PHASE);
                }
                return single(one(*a));
            }
        }
        let mut out = Tally::default();
        for (k, v) in self.driver(guest, SHARED).items() {
            out.add(phase_of(&k).unwrap_or(OTHER_PHASE), v);
        }
        out
    }
}

// ---- printing -----------------------------------------------------------

fn print_rows(title: &str, rows: &Rows, runner: f64, total: f64, ms: f64) {
    println!("\n== {title}");
    println!(
        "{:<28} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6}",
        "", "own", "mem", "direct", "sse", "x87", "abi", "runner", "all", "%thr", "ms"
    );
    let acq_total = rows.acq_total();
    let mut order: Vec<usize> = (0..rows.keys.len()).collect();
    let kinds_sum = |r: &[f64; 7]| -> f64 { r[..6].iter().fold(0.0, |a, b| a + b) };
    order.sort_by(|a, b| {
        let sa = kinds_sum(&rows.vals[*a]);
        let sb = kinds_sum(&rows.vals[*b]);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
    for i in order {
        let row = &rows.vals[i];
        let share = runner * row[ACQ] / acq_total;
        let allin = kinds_sum(row) + share;
        println!(
            "{:<28} {:>6.0} {:>6.0} {:>6.0} {:>6.0} {:>6.0} {:>6.0} {:>6.0} | {:>6.0} {:>6.2} {:>6.3}",
            rows.keys[i],
            row[0],
            row[1],
            row[2],
            row[3],
            row[4],
            row[5],
            share,
            allin,
            100.0 * allin / total,
            ms * allin / total
        );
    }
}

fn join_pairs(items: &[(String, f64)]) -> String {
    let parts: Vec<String> = items.iter().map(|(k, v)| format!("{k} {v:.0}")).collect();
    parts.join(", ")
}

struct Options {
    xbe: String,
    functions: String,
    profile: String,
    work: String,
    objdump: String,
    ms: f64,
    log: Option<String>,
}

fn parse_options(args: &[String]) -> Result<Option<Options>> {
    let mut xbe: Option<String> = None;
    let mut functions: Option<String> = None;
    let mut profile: Option<String> = None;
    let mut work: Option<String> = None;
    let mut objdump = "llvm-objdump".to_string();
    let mut ms = 0.0f64;
    let mut log: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        let (flag, inline) = match args[i].split_once('=') {
            Some((f, v)) => (f.to_string(), Some(v.to_string())),
            None => (args[i].clone(), None),
        };
        let value = |i: &mut usize| -> Result<String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            *i += 1;
            match args.get(*i) {
                Some(v) => Ok(v.clone()),
                None => bail!("{flag} needs a value"),
            }
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--xbe" => xbe = Some(value(&mut i)?),
            "--functions" => functions = Some(value(&mut i)?),
            "--profile" => profile = Some(value(&mut i)?),
            "--work" => work = Some(value(&mut i)?),
            "--objdump" => objdump = value(&mut i)?,
            "--ms" => {
                let v = value(&mut i)?;
                ms = v.parse::<f64>().map_err(|_| anyhow!("--ms wants a number, got {v}"))?;
            }
            "--log" => log = Some(value(&mut i)?),
            other => bail!("unknown option {other}\n\n{USAGE}"),
        }
        i += 1;
    }
    let (Some(xbe), Some(functions), Some(profile), Some(work)) = (xbe, functions, profile, work) else {
        bail!("--xbe, --functions, --profile and --work are required\n\n{USAGE}");
    };
    Ok(Some(Options { xbe, functions, profile, work, objdump, ms, log }))
}

pub fn run(args: &[String]) -> Result<bool> {
    if args.is_empty() {
        print!("{USAGE}");
        return Ok(false);
    }
    let Some(opts) = parse_options(args)? else {
        print!("{USAGE}");
        return Ok(true);
    };
    fs::create_dir_all(&opts.work).with_context(|| format!("creating {}", opts.work))?;
    let list = fs::read_to_string(&opts.functions).with_context(|| format!("reading {}", opts.functions))?;
    let mut functions: Vec<u32> = Vec::new();
    for l in list.lines() {
        if l.starts_with("0x") {
            if let Some(first) = l.split_whitespace().next() {
                functions.push(parse_hex(first)?);
            }
        }
    }
    let image = Image::open(&opts.xbe)?;
    let graph = Graph::build(&image, &functions, Path::new(&opts.work), &opts.objdump)?;
    let stacks = load_profile(&opts.profile)?;
    let total: f64 = stacks.iter().map(|s| s.n).sum();
    if total == 0.0 {
        bail!("{}/profile.folded holds no samples", opts.profile);
    }
    let ms = if opts.ms == 0.0 { 100.0 } else { opts.ms };
    let mut at = Attribution::new(&graph, &stacks);

    let mut cats = Tally::default();
    let mut host = Tally::default();
    // by[0] owner, by[1] primary, by[2] phase
    let mut by: [Rows; 3] = [Rows::default(), Rows::default(), Rows::default()];
    let mut consumer = Tally::default();
    let mut via: BTreeMap<String, Tally> = BTreeMap::new();
    let mut havok = Tally::default();
    let mut havok_driver: BTreeMap<String, Tally> = BTreeMap::new();
    let mut entries = Tally::default();
    let mut self_fn: BTreeMap<u32, f64> = BTreeMap::new();
    let mut self_order: Vec<u32> = Vec::new();
    let mut conf = Tally::default();
    let mut hooks: HashSet<u32> = HashSet::new();
    if let Some(log) = &opts.log {
        let bytes = fs::read(log).with_context(|| format!("reading {log}"))?;
        let text = String::from_utf8_lossy(&bytes);
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("feature plan: 0x") {
                let n = rest.chars().take_while(|c| matches!(c, '0'..='9' | 'a'..='f')).count();
                if n > 0 && rest[n..].starts_with(' ') {
                    if let Ok(a) = u32::from_str_radix(&rest[..n], 16) {
                        hooks.insert(a);
                    }
                }
            }
        }
    }

    for s in &stacks {
        let n = s.n;
        cats.add(s.cat, n);
        if s.guest.is_empty() {
            host.add(&host_class(&s.frames), n);
            continue;
        }
        let leaf = s.guest[s.guest.len() - 1];
        let (o, c) = owner(leaf);
        let k = kind_index(&kind(&s.frames, s.cat));
        let acquire = s.frames.last().map(|f| f == "h2abi_v1_fast_acquire").unwrap_or(false);
        if s.cat == "guest" {
            if !self_fn.contains_key(&leaf) {
                self_order.push(leaf);
            }
            *self_fn.entry(leaf).or_insert(0.0) += n;
            conf.add(c, n);
        }
        let splits: [Tally; 3] = [single(o), at.driver(&s.guest, SHARED), at.phase(&s.guest)];
        for (which, d) in splits.iter().enumerate() {
            for (name, v) in d.items() {
                by[which].add(&name, k, v * n);
                if acquire {
                    by[which].add(&name, ACQ, v * n);
                }
            }
        }
        let mut through: Vec<&str> = SERVICE.to_vec();
        if is_havok(o) && s.guest.iter().any(|a| RAY.contains(a)) {
            through.push("havok");
            through.push("havok_glue");
        }
        for (name, v) in at.driver(&s.guest, &through).items() {
            consumer.add(&name, v * n);
            via.entry(name.clone()).or_default().add(o, v * n);
        }
        if is_havok(o) {
            let mut stage = format!("other {o}");
            'find: for a in s.guest.iter().rev() {
                for (sname, members) in HAVOK_STAGES {
                    if members.contains(a) {
                        stage = sname.to_string();
                        break 'find;
                    }
                }
            }
            havok.add(&stage, n);
            let mut wide: Vec<&str> = SHARED.to_vec();
            wide.push("havok");
            wide.push("havok_glue");
            wide.push("coll");
            for (name, v) in at.driver(&s.guest, &wide).items() {
                havok_driver.entry(stage.clone()).or_default().add(&name, v * n);
            }
        }
        if acquire {
            let empty: Vec<String> = Vec::new();
            let sites = graph.icalls.get(&leaf).unwrap_or(&empty);
            let direct_callers = graph.call_sites.get(&leaf).copied().unwrap_or(0);
            let why = if hooks.contains(&leaf) {
                "a hooked point, entered from its Rust hook"
            } else if graph.taken.contains(&leaf) && direct_callers == 0 {
                "indirect entry: address-taken, no direct caller"
            } else if sites.iter().any(|x| !x.contains("[0x") || x.contains('+') || x.contains('*')) {
                "resume in a function that makes indirect calls"
            } else if graph.calls.get(&leaf).map(|m| m.keys().any(|t| hooks.contains(t))).unwrap_or(false) {
                "resume in a function that calls a hooked point"
            } else {
                "resume after a deeper unwind, a preemption or a refused direct call"
            };
            entries.add(why, n);
        }
    }

    let itotal = total as u64;
    println!("samples {itotal}");
    let cat_parts: Vec<String> = cats
        .most_common(usize::MAX)
        .iter()
        .map(|(c, n)| format!("{c} {} ({:.2}%)", *n as u64, 100.0 * n / total))
        .collect();
    println!("categories: {}", cat_parts.join(", "));
    let mut runner = 0.0f64;
    for (k, n) in host.items() {
        if k.starts_with("runner") {
            runner += n;
        }
    }
    println!("\n== samples with no guest frame");
    for (k, n) in host.most_common(usize::MAX) {
        println!("{:>6} {:>5.2}%  {k}", n as u64, 100.0 * n / total);
    }
    println!("runner and scheduler together: {} ({:.2}%)", runner as u64, 100.0 * runner / total);
    print_rows("by owning code family", &by[0], runner, total, ms);
    print_rows(
        "by primary family (math, CRT, datum and function helpers charged to their caller)",
        &by[1],
        runner,
        total,
        ms,
    );
    print_rows("by rewrite phase", &by[2], runner, total, ms);

    println!("\n== projected saving per phase, ms/tick (own code k times faster; emulation, ABI and");
    println!("   runner removed; 40% of x87 kept; 10% of the phase kept as boundary cost)");
    let acq_total = by[2].acq_total();
    let mut phases: Vec<usize> = (0..by[2].keys.len()).collect();
    phases.sort_by(|a, b| by[2].keys[*a].cmp(&by[2].keys[*b]));
    for i in phases {
        let row = &by[2].vals[i];
        let share = runner * row[ACQ] / acq_total;
        let allin = row[..6].iter().fold(0.0, |a, b| a + b) + share;
        let mut out: Vec<String> = Vec::new();
        for k in [2.0f64, 3.0, 4.0] {
            let saved = row[1] + row[2] + row[3] + row[5] + share + row[0] * (1.0 - 1.0 / k) + 0.6 * row[4] - 0.10 * allin;
            out.push(format!("{:.2}", ms * saved / total));
        }
        println!("{:<28} all-in {:.3}  saves {}", by[2].keys[i], ms * allin / total, out.join(" / "));
    }

    println!("\n== by end consumer (collision, animation, cache and model lookups charged to who asked)");
    for (name, n) in consumer.most_common(usize::MAX) {
        let v = via.get(&name).map(|t| t.most_common(6)).unwrap_or_default();
        println!("{:<11} {:>6.0} {:>5.2}%  via {}", name, n, 100.0 * n / total, join_pairs(&v));
    }

    println!("\n== Havok and its glue by stage");
    for (stage, n) in havok.most_common(usize::MAX) {
        let v = havok_driver.get(&stage).map(|t| t.most_common(5)).unwrap_or_default();
        println!("{:<32} {:>5} {:>5.2}%  asked by {}", stage, n as u64, 100.0 * n / total, join_pairs(&v));
    }

    println!("\n== runner entries by cause (samples in h2abi_v1_fast_acquire, one per runner entry)");
    let entry_total = entries.sum().max(1.0);
    for (why, n) in entries.most_common(usize::MAX) {
        println!("{:>5} {:>5.1}%  {why}", n as u64, 100.0 * n / entry_total);
    }

    println!("\n== confidence of the owner map over guest self samples");
    let conf_total = conf.sum().max(1.0);
    let conf_parts: Vec<String> = ["H", "M", "L"]
        .iter()
        .map(|c| format!("{c} {} ({:.1}%)", conf.get(c) as u64, 100.0 * conf.get(c) / conf_total))
        .collect();
    println!("{}", conf_parts.join(", "));

    // Where sim-budget.md's three-call census left its Unreached and Multiple rows.
    let mut roots: BTreeMap<u32, &str> = BTreeMap::new();
    for (group, list) in OLD_GROUPS {
        for x in list.split_whitespace() {
            roots.insert(parse_hex(x)?, *group);
        }
    }
    let mut reach: HashMap<u32, BTreeSet<&str>> = HashMap::new();
    for (r, group) in &roots {
        let mut frontier: BTreeSet<u32> = BTreeSet::new();
        frontier.insert(*r);
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        seen.insert(*r);
        for depth in 0..4u32 {
            for f in &frontier {
                reach.entry(*f).or_default().insert(*group);
            }
            let mut next: BTreeSet<u32> = BTreeSet::new();
            if depth < 3 {
                for f in &frontier {
                    let mut edges = graph.out_edges(*f);
                    for (from, extra) in OLD_EXTRA {
                        if from == f {
                            edges.extend_from_slice(extra);
                        }
                    }
                    for t in edges {
                        let other_root = match roots.get(&t) {
                            Some(g) => g != group,
                            None => false,
                        };
                        if !seen.contains(&t) && !other_root {
                            seen.insert(t);
                            next.insert(t);
                        }
                    }
                }
            }
            frontier = next;
        }
    }
    let mut unreached = Tally::default();
    let mut multiple = Tally::default();
    for f in &self_order {
        let n = self_fn.get(f).copied().unwrap_or(0.0);
        let count = reach.get(f).map(|s| s.len()).unwrap_or(0);
        if count != 1 {
            if count == 0 {
                unreached.add(owner(*f).0, n);
            } else {
                multiple.add(owner(*f).0, n);
            }
        }
    }
    for (name, c) in [("Unreached", &unreached), ("Multiple", &multiple)] {
        println!("\n== three-call census {name}: {} self samples, now owned by", c.sum() as u64);
        let parts: Vec<String> = c.most_common(usize::MAX).iter().map(|(k, v)| format!("{k} {}", *v as u64)).collect();
        println!("{}", parts.join(", "));
    }
    Ok(true)
}
