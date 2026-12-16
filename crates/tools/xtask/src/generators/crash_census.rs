//! `cargo xtask gen crash-census`: the named crashes a normal game can reach,
//! ranked by how early they fire (docs/engine/notes/2026-11-30-crash-census.md).
//!
//!   cargo xtask gen crash-census            markdown report on stdout
//!   cargo xtask gen crash-census --json     the findings as JSON
//!
//! Sources (the static part needs only the checkout):
//!
//!  1. hs builtin gaps: the retail evaluators 0x29ed00..0x2ae000 that have no
//!     `sim_script::natives` body and are not HOOKED
//!     (crates/engine/engine/src/hs_runtime/builtins.rs). Which of them a map's
//!     scripts reach needs the disc: `$H2_DISC` (an ISO path with no `github`
//!     in it is safest for tool sandboxes) and `h2 hs MAP --builtins` per map.
//!     Without the disc the static part still prints the counts.
//!  2. guest callouts: every callee the Rust rows declare (ai_update, havok
//!     shell and bracket, players, effects, lights, game, players_phases).
//!     Each target is looked up in the lift's pruned table, read from the image
//!     module (`$H2_IMAGE_LIB`, default the agent image's fast module). A target
//!     in left-out code that no Rust hook owns stops by name.
//!  3. panic!/unimplemented! sites in the rewrites crates that are named gaps
//!     (a "not ported", "gap", "no lifted fallback" message, or `gap!`), split
//!     from the declined cases of the render and collision ports and from
//!     the invariant guards, which are counted and not ranked.
//!
//! Rank: boot and menu, then every multiplayer tick, then every campaign tick,
//! then per-map script calls (campaign order, 01a first), then rare events.
//!
//! `hs-gen` reads the same gap list through [`hs_gaps`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};

/// Hand-written byte scanners: the xtask carries no regex crate.
pub(super) mod scan {
    pub fn is_word(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_'
    }

    pub fn is_hex_us(b: u8) -> bool {
        matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'_')
    }

    pub fn is_hex_lc(b: u8) -> bool {
        matches!(b, b'0'..=b'9' | b'a'..=b'f')
    }

    pub fn is_space(b: u8) -> bool {
        matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
    }

    /// The first position at or after `from` where `needle` starts.
    pub fn find(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
        if needle.is_empty() || from > hay.len() || hay.len() - from < needle.len() {
            return None;
        }
        hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
    }

    pub fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }

    /// A hex literal, with an optional `0x` and any `_`.
    pub fn hexv(s: &str) -> Option<u64> {
        let s = s.trim().replace('_', "");
        let s = s.strip_prefix("0x").unwrap_or(&s);
        u64::from_str_radix(s, 16).ok()
    }

    pub fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0)).collect()
    }

    /// Newlines before `pos`, plus one.
    pub fn line_of(b: &[u8], pos: usize) -> usize {
        b[..pos.min(b.len())].iter().filter(|&&c| c == b'\n').count() + 1
    }

    /// A cursor over bytes; each step either consumes or leaves the position.
    pub struct Sc<'a> {
        pub b: &'a [u8],
        pub p: usize,
    }

    impl<'a> Sc<'a> {
        pub fn at(b: &'a [u8], p: usize) -> Self {
            Sc { b, p: p.min(b.len()) }
        }

        /// Skips whitespace; whether any was there.
        pub fn ws(&mut self) -> bool {
            let s = self.p;
            while self.p < self.b.len() && is_space(self.b[self.p]) {
                self.p += 1;
            }
            self.p > s
        }

        pub fn lit(&mut self, s: &str) -> bool {
            if self.b[self.p..].starts_with(s.as_bytes()) {
                self.p += s.len();
                true
            } else {
                false
            }
        }

        pub fn run(&mut self, f: impl Fn(u8) -> bool) -> &'a [u8] {
            let s = self.p;
            while self.p < self.b.len() && f(self.b[self.p]) {
                self.p += 1;
            }
            &self.b[s..self.p]
        }

        pub fn peek(&self) -> Option<u8> {
            self.b.get(self.p).copied()
        }
    }
}

use scan::{Sc, find, hexv, is_hex_lc, is_hex_us, is_space, is_word, line_of, text, unhex};

const CRATES: &[&str] = &[
    "engine",
    "sim-ai",
    "sim-anim",
    "sim-bridge",
    "sim-collision",
    "sim-collision-bridge",
    "sim-core",
    "sim-effects",
    "sim-game",
    "sim-havok",
    "sim-net",
    "sim-objects",
    "sim-players",
    "sim-script",
    "sim-sound",
    "sim-state",
    "sim-tags",
    "sim-world",
    "render-bridge",
    "native-render",
];
// Campaign order, 01a first; the menu and shared maps are not levels.
const CAMPAIGN: &[&str] = &[
    "01a_tutorial",
    "01b_spacestation",
    "03a_oldmombasa",
    "03b_newmombasa",
    "04a_gasgiant",
    "04b_floodlab",
    "05a_deltaapproach",
    "05b_deltatowers",
    "06a_sentinelwalls",
    "06b_floodzone",
    "07a_highcharity",
    "07b_forerunnership",
    "08a_deltacliffs",
    "08b_deltacontrol",
    "00a_introduction",
];
const MULTI: &[&str] = &[
    "ascension",
    "beavercreek",
    "burial_mounds",
    "coagulation",
    "colossus",
    "cyclotron",
    "foundation",
    "headlong",
    "lockout",
    "midship",
    "waterworks",
    "zanzibar",
];
const MENU: &[&str] = &["mainmenu"];

const RETAIL: (u64, u64) = (0x0029_ED00, 0x002A_E000);
const DEFAULT_IMAGE: &str = "/Volumes/Builds/h2recomp/image/fast/libh2game.dylib";

const TIERS: [&str; 5] = ["boot/menu", "multiplayer", "campaign tick", "per-map script call", "rare event"];

/// Evaluators the VM answers itself (`hs::vm::Native`), whatever the engine adapter has.
const VM_NATIVE: &[u64] = &[0x002A_0C40, 0x002A_0C90, 0x002A_29D0, 0x002A_2A50];

pub(super) fn repo() -> PathBuf {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    p.canonicalize().unwrap_or(p)
}

fn rw() -> PathBuf {
    repo().join("crates").join("engine")
}

fn natives_dir() -> PathBuf {
    rw().join("sim-script/src/natives")
}

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("could not read {}", path.display()))
}

// ---------------------------------------------------------------- the image

/// The retail executable's sections, for reading by virtual address.
pub(super) struct Xbe {
    pub data: Vec<u8>,
    /// (virtual address, virtual size, raw address, raw size).
    secs: Vec<(u32, u32, u32, u32)>,
}

fn le32(x: &[u8], off: usize) -> Result<u32> {
    let b = x.get(off..off + 4).ok_or_else(|| anyhow!("the executable ends before offset {off:#x}"))?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl Xbe {
    pub fn open(path: &str) -> Result<Self> {
        let data = read_bytes(Path::new(path))?;
        let base = le32(&data, 0x104)?;
        let n = le32(&data, 0x11C)?;
        let sh = le32(&data, 0x120)?;
        let mut secs = Vec::new();
        for i in 0..n as i64 {
            let off = sh as i64 - base as i64 + i * 56;
            if off < 0 {
                bail!("section header {i} before the start of the executable");
            }
            let off = off as usize;
            secs.push((le32(&data, off + 4)?, le32(&data, off + 8)?, le32(&data, off + 12)?, le32(&data, off + 16)?));
        }
        Ok(Xbe { data, secs })
    }

    /// Up to `n` bytes at `va` from the section holding it (a short read at the end of the file).
    pub fn try_read(&self, va: u32, n: usize) -> Option<&[u8]> {
        for &(sva, vs, ra, _rs) in &self.secs {
            if (sva as u64) <= va as u64 && (va as u64) < sva as u64 + vs as u64 {
                let start = (ra as usize + (va - sva) as usize).min(self.data.len());
                let end = (start + n).min(self.data.len());
                return Some(&self.data[start..end]);
            }
        }
        None
    }

    pub fn read(&self, va: u32, n: usize) -> Result<&[u8]> {
        self.try_read(va, n).ok_or_else(|| anyhow!("address {va:#x} is in no section"))
    }

    pub fn u32(&self, va: u32) -> Result<u32> {
        let b = self.read(va, 4)?;
        if b.len() < 4 {
            bail!("a short read at {va:#x}");
        }
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn cstr(&self, va: u32) -> Result<String> {
        let b = self.read(va, 64)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(text(&b[..end]))
    }
}

fn xbe_path() -> Option<String> {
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
    None
}

/// Evaluators in the retail range the VM discards (the unevaluated and evaluated stubs,
/// `hs::vm::image::stub_shape_bytes`), by their opening bytes; empty without the XBE.
fn xbe_stubs(path: Option<&str>) -> Result<HashSet<u64>> {
    let mut out = HashSet::new();
    let Some(path) = path else { return Ok(out) };
    if !Path::new(path).exists() {
        return Ok(out);
    }
    let x = Xbe::open(path)?;
    // The whole stub, the rel32 of each call masked (`hs::vm::image::UNEVALUATED`
    // and `EVALUATED`). The evaluated prologue also opens every real evaluator,
    // so a prefix match would call each of them a stub.
    let unevaluated: [u8; 14] = [0x8b, 0x4c, 0x24, 0x08, 0x33, 0xc0, 0xe8, 0, 0, 0, 0, 0xc2, 0x0c, 0x00];
    let evaluated_head = unhex("0fbf4424048b0485e04447008b4c240c568b74240c518d500e0fbf400c525056e8");
    let evaluated_tail = unhex("85c0740933c08bcee8");
    let evaluated_end = unhex("5ec20c00");
    let mut ev = RETAIL.0;
    while ev < RETAIL.1 {
        if let Some(b) = x.try_read(ev as u32, 64) {
            if b.len() >= 14 && b[..7] == unevaluated[..7] && b[11..14] == unevaluated[11..] {
                out.insert(ev);
            } else {
                let n = evaluated_head.len();
                let m = n + 4 + evaluated_tail.len();
                if b.starts_with(&evaluated_head)
                    && b.get(n + 4..m) == Some(&evaluated_tail[..])
                    && b.get(m + 4..m + 8) == Some(&evaluated_end[..])
                {
                    out.insert(ev);
                }
            }
        }
        ev += 16;
    }
    Ok(out)
}

// ----------------------------------------------------------------- source files

fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        if path.is_dir() {
            walk(&path, &format!("{prefix}/{name}"), out);
        } else if name.ends_with(".rs") {
            out.push(format!("{prefix}/{name}"));
        }
    }
}

/// Every .rs file under a crate's src, relative to crates/engine.
fn git_files() -> Vec<String> {
    let rw = rw();
    let mut out = Vec::new();
    for c in CRATES {
        walk(&rw.join(c).join("src"), &format!("{c}/src"), &mut out);
    }
    out.sort();
    out
}

fn is_test_path(f: &str) -> bool {
    let parts: Vec<&str> = f.split('/').collect();
    let last = parts.len() - 1;
    for (i, p) in parts.iter().enumerate() {
        if i < last {
            if matches!(*p, "tests" | "test" | "benches") {
                return true;
            }
        } else if matches!(*p, "tests.rs" | "test.rs" | "benches.rs") {
            return true;
        }
    }
    f.ends_with("_test.rs") || f.ends_with("_tests.rs") || f.ends_with("tests.rs")
}

fn read_rw(f: &str) -> Result<Vec<u8>> {
    read_bytes(&rw().join(f))
}

// ---------------------------------------------------------------- hs builtins

/// `Spec::new(0x..., "name"` over one file's bytes: (evaluator, name).
fn spec_new_matches(b: &[u8]) -> Vec<(u64, String)> {
    fn one(b: &[u8], k: usize) -> Option<(u64, String, usize)> {
        let mut s = Sc::at(b, k + "Spec::new(".len());
        s.ws();
        if !s.lit("0x") {
            return None;
        }
        let h = s.run(is_hex_us);
        if h.is_empty() {
            return None;
        }
        s.ws();
        if !s.lit(",") {
            return None;
        }
        s.ws();
        if !s.lit("\"") {
            return None;
        }
        let n = s.run(|c| c != b'"');
        if n.is_empty() || !s.lit("\"") {
            return None;
        }
        Some((hexv(&text(h))?, text(n), s.p))
    }
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = find(b, i, b"Spec::new(") {
        if let Some((ev, name, end)) = one(b, k) {
            out.push((ev, name));
            i = end;
        } else {
            i = k + 1;
        }
    }
    out
}

/// evaluator -> first name, from every `Spec::new(0x..., "name", ...)`.
pub(super) fn native_specs() -> Result<BTreeMap<u64, String>> {
    let dir = natives_dir();
    let mut names: Vec<String> = fs::read_dir(&dir)
        .with_context(|| format!("could not list {}", dir.display()))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut out = BTreeMap::new();
    for n in names {
        if !n.ends_with(".rs") || n == "tests.rs" {
            continue;
        }
        for (ev, name) in spec_new_matches(&read_bytes(&dir.join(&n))?) {
            out.entry(ev).or_insert(name);
        }
    }
    Ok(out)
}

/// Every `0x[0-9a-f_]+` token in `b`.
fn hex_tokens(b: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"0x") {
            let mut s = Sc::at(b, i + 2);
            if !s.run(is_hex_us).is_empty() {
                out.push(text(&b[i..s.p]));
                i = s.p;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub(super) fn hooked() -> Result<HashSet<u64>> {
    let b = read_rw("engine/src/hs_runtime/builtins.rs")?;
    let head = b"const HOOKED: &[u32] = &[";
    let start = find(&b, 0, head).ok_or_else(|| anyhow!("no `const HOOKED` in hs_runtime/builtins.rs"))? + head.len();
    let end = find(&b, start, b"];").ok_or_else(|| anyhow!("`const HOOKED` has no end"))?;
    Ok(hex_tokens(&b[start..end]).iter().filter_map(|t| hexv(t)).collect())
}

fn run_h2(args: &[&str]) -> Result<(String, i32)> {
    let o = Command::new("h2").args(args).output().context("could not run `h2` (is it on PATH?)")?;
    Ok((String::from_utf8_lossy(&o.stdout).into_owned(), o.status.code().unwrap_or(-1)))
}

/// Map names the disc holds, from `h2 maps`: (name, second column).
pub(super) fn disc_maps() -> Result<Vec<(String, String)>> {
    let (out, _) = run_h2(&["maps"])?;
    let mut names = Vec::new();
    for line in out.lines() {
        if line.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let t: Vec<&str> = line.split_whitespace().collect();
        if t.len() < 3 {
            continue;
        }
        let Some(stem) = t[0].strip_suffix(".map") else { continue };
        if stem.is_empty() || t[1].is_empty() || !t[1].bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        names.push((stem.to_string(), t[2].to_string()));
    }
    Ok(names)
}

/// One `h2 hs MAP --builtins` line: (index, name, args, evaluator).
fn parse_builtin_line(line: &str) -> Option<(u32, String, String, u64)> {
    let b = line.as_bytes();
    let mut s = Sc::at(b, 0);
    s.ws();
    let d = s.run(|c| c.is_ascii_digit());
    if d.is_empty() || !s.ws() {
        return None;
    }
    let name = s.run(|c| !is_space(c));
    if name.is_empty() || !s.ws() || !s.lit("(") {
        return None;
    }
    let args = s.run(|c| c != b')');
    if !s.lit(")") || !s.ws() || !s.lit("->") || !s.ws() {
        return None;
    }
    if s.run(|c| !is_space(c)).is_empty() || !s.ws() || !s.lit("eval=0x") {
        return None;
    }
    let h = s.run(is_hex_lc);
    if h.is_empty() {
        return None;
    }
    Some((text(d).parse().ok()?, text(name), text(args), u64::from_str_radix(&text(h), 16).ok()?))
}

/// The builtins a map's scripts call, and `h2`'s exit code.
pub(super) fn map_builtins(name: &str) -> Result<(Vec<(u32, String, String, u64)>, i32)> {
    let (out, rc) = run_h2(&["hs", name, "--builtins"])?;
    Ok((out.lines().filter_map(parse_builtin_line).collect(), rc))
}

/// A gap evaluator: the names it goes by per builtin index, and the maps that reach it.
#[derive(Default)]
pub(super) struct Gap {
    pub names: BTreeMap<u32, String>,
    pub maps: Vec<String>,
}

/// Gap evaluators, and the per-map reach counts in the order the maps were read.
pub(super) fn hs_gaps(
    specs: &BTreeMap<u64, String>,
    hook: &HashSet<u64>,
) -> Result<(BTreeMap<u64, Gap>, Vec<(String, Option<usize>)>)> {
    let mut order: Vec<String> = Vec::new();
    let mut have: HashSet<String> = HashSet::new();
    for (n, _) in disc_maps()? {
        if have.insert(n.clone()) {
            order.push(n);
        }
    }
    let mut vm_own: HashSet<u64> = VM_NATIVE.iter().copied().collect();
    vm_own.extend(xbe_stubs(xbe_path().as_deref())?);
    let mut reach: Vec<(String, Option<usize>)> = Vec::new();
    let mut gaps: BTreeMap<u64, Gap> = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    for n in MENU.iter().chain(CAMPAIGN).chain(MULTI) {
        names.push(n.to_string());
    }
    for m in &order {
        if m == "shared" || m == "single_player_shared" {
            names.push(m.clone());
        }
    }
    for name in names {
        if !have.contains(&name) {
            continue;
        }
        let (calls, rc) = map_builtins(&name)?;
        if rc != 0 {
            reach.push((name, None));
            continue;
        }
        reach.push((name.clone(), Some(calls.len())));
        for (idx, bname, _args, ev) in calls {
            if !(RETAIL.0 <= ev && ev < RETAIL.1) || specs.contains_key(&ev) || hook.contains(&ev) || vm_own.contains(&ev) {
                continue;
            }
            let g = gaps.entry(ev).or_default();
            g.names.insert(idx, bname);
            g.maps.push(name.clone());
        }
    }
    Ok((gaps, reach))
}

fn area(name: &str) -> &'static str {
    const T: &[(&str, &str)] = &[
        ("ai_", "ai"),
        ("object_", "object"),
        ("unit_", "unit"),
        ("vehicle", "vehicle"),
        ("sound_", "sound"),
        ("music_", "sound"),
        ("camera_", "camera"),
        ("cinematic", "cinematic"),
        ("game_", "game"),
        ("player", "player"),
        ("device_", "device"),
        ("effect", "effect"),
        ("hud", "hud"),
        ("objectives", "hud"),
        ("render", "render"),
        ("scenery", "object"),
        ("volume_", "volume"),
        ("cs_", "command-script"),
        ("physics", "physics"),
        ("weapon", "weapon"),
        ("player", "player"),
        ("mission", "game"),
        ("campaign", "game"),
        ("cheat", "game"),
        ("texture_camera", "camera"),
        ("pvs", "camera"),
    ];
    for (prefix, a) in T {
        if name.starts_with(prefix) || name.starts_with(&format!("b_{prefix}")) {
            return *a;
        }
    }
    "other"
}

fn map_key(name: &str) -> (i64, usize, String) {
    if MENU.contains(&name) {
        return (0, 0, name.to_string());
    }
    if let Some(i) = CAMPAIGN.iter().position(|c| *c == name) {
        return (2, i, name.to_string());
    }
    if let Some(i) = MULTI.iter().position(|c| *c == name) {
        return (1, i, name.to_string());
    }
    (3, 0, name.to_string())
}

struct Finding {
    kind: &'static str,
    tier: usize,
    site: String,
    owner: String,
    area: String,
    when: String,
    sort: [i64; 5],
    maps: Option<Vec<String>>,
}

fn hs_findings(gaps: Option<&BTreeMap<u64, Gap>>) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some(gaps) = gaps else { return out };
    for (&ev, g) in gaps {
        let uniq: BTreeSet<&String> = g.maps.iter().collect();
        let mut maps: Vec<String> = uniq.into_iter().cloned().collect();
        maps.sort_by_key(|m| map_key(m));
        let names: Vec<&String> = g.names.values().collect();
        let menu = maps.iter().any(|m| MENU.contains(&m.as_str()));
        let mp: Vec<&String> = maps.iter().filter(|m| MULTI.contains(&m.as_str())).collect();
        let camp: Vec<&String> = maps.iter().filter(|m| CAMPAIGN.contains(&m.as_str())).collect();
        let (tier, mut wh) = if menu {
            (0, "mainmenu.map scripts (boot/menu)".to_string())
        } else if !mp.is_empty() {
            let list: Vec<&str> = mp.iter().take(4).map(|s| s.as_str()).collect();
            let more = if mp.len() > 4 { format!(" +{}", mp.len() - 4) } else { String::new() };
            (1, format!("every match on {}{}", list.join(", "), more))
        } else {
            (3, String::new())
        };
        if !camp.is_empty() {
            if !wh.is_empty() {
                wh.push_str("; ");
            }
            wh.push_str(&format!("campaign {}", camp[0]));
            if camp.len() > 1 {
                wh.push_str(&format!(" +{} more", camp.len() - 1));
            }
        }
        // Within the per-map tier, the earliest campaign level and then the widest reach first.
        let first = maps.iter().map(|m| map_key(m)).min().unwrap_or((9, 0, String::new()));
        let shown: Vec<&str> = names.iter().take(3).map(|s| s.as_str()).collect();
        let when = if wh.is_empty() {
            let m3: Vec<&str> = maps.iter().take(3).map(|s| s.as_str()).collect();
            format!("scripts of {}", m3.join(", "))
        } else {
            wh
        };
        out.push(Finding {
            kind: "hs builtin gap",
            tier,
            site: format!("{ev:#010x} {}", shown.join("/")),
            owner: "Scripts".to_string(),
            area: names.first().map(|n| area(n)).unwrap_or("other").to_string(),
            when,
            sort: [
                tier as i64,
                if tier != 0 { first.0 } else { 0 },
                first.1 as i64,
                -(maps.len() as i64),
                ev as i64,
            ],
            maps: Some(maps),
        });
    }
    out
}

// -------------------------------------------------------------- pruned table

struct PrunedTable {
    /// entry -> (point, feature).
    roots: HashMap<u64, (String, String)>,
    /// Sorted (start, end, root).
    ranges: Vec<(u64, u64, u64)>,
}

/// One `(root|range)\t<8 hex>\t<rest>\n` line at `i`; where it ends.
fn table_line(b: &[u8], i: usize) -> Option<usize> {
    let mut s = Sc::at(b, i);
    if !(s.lit("root") || s.lit("range")) || !s.lit("\t") {
        return None;
    }
    for _ in 0..8 {
        if s.p >= b.len() || !is_hex_lc(b[s.p]) {
            return None;
        }
        s.p += 1;
    }
    if !s.lit("\t") {
        return None;
    }
    s.run(|c| c != b'\n');
    if !s.lit("\n") {
        return None;
    }
    Some(s.p)
}

/// The roots and sorted ranges the lift left in the image module, or None.
fn pruned_table(path: &str) -> Result<Option<PrunedTable>> {
    let Ok(data) = fs::read(path) else { return Ok(None) };
    let mut found = None;
    for i in 0..data.len() {
        if (data[i] == b'r') && table_line(&data, i).is_some() {
            let mut j = i;
            while let Some(e) = table_line(&data, j) {
                j = e;
            }
            found = Some((i, j));
            break;
        }
    }
    let Some((i, j)) = found else { return Ok(None) };
    let mut roots = HashMap::new();
    let mut ranges = Vec::new();
    for line in text(&data[i..j]).split_terminator('\n') {
        let f: Vec<&str> = line.split('\t').collect();
        let h = |k: usize| -> Result<u64> {
            let s = f.get(k).ok_or_else(|| anyhow!("short table line {line:?}"))?;
            u64::from_str_radix(s, 16).map_err(|_| anyhow!("bad hex {s:?} in table line {line:?}"))
        };
        if f[0] == "root" {
            let (p, ft) = (f.get(2), f.get(3));
            let (Some(p), Some(ft)) = (p, ft) else { bail!("short table line {line:?}") };
            roots.insert(h(1)?, (p.to_string(), ft.to_string()));
        } else {
            ranges.push((h(1)?, h(2)?, h(3)?));
        }
    }
    ranges.sort();
    Ok(Some(PrunedTable { roots, ranges }))
}

fn pruned_lookup(t: &PrunedTable, addr: u64) -> Option<(u64, u64, u64)> {
    let n = t.ranges.partition_point(|r| r.0 <= addr);
    if n == 0 {
        return None;
    }
    let r = t.ranges[n - 1];
    if r.0 <= addr && addr < r.1 { Some(r) } else { None }
}

// ------------------------------------------------------------------- callouts

/// Where a row's callees live: file -> (owner track, tier, "fires when").
const DECL_FILES: &[(&str, &str, usize, &str)] = &[
    ("engine/src/ai_update/callees.rs", "AI", 2, "the AI row (tick phase 3) calls it; campaign ticks with AI on"),
    ("engine/src/havok_shell.rs", "Physics", 1, "row 11, the Havok step shell, every tick with bodies"),
    ("engine/src/havok_bracket.rs", "Physics", 1, "the Havok checkpoint bracket, every tick"),
    ("engine/src/lights_seam/rows.rs", "Effects", 1, "row 16, the light walk, every tick"),
    ("engine/src/lights_seam/leaves.rs", "Effects", 1, "row 16, the light walk, every tick"),
    ("engine/src/players_seam/calls.rs", "Players", 1, "rows 1 and 18, the players, every tick"),
    ("engine/src/players_phases/row.rs", "Players", 1, "row 26, first person, every tick with a local player"),
    ("engine/src/effects_seam/rows.rs", "Effects", 1, "row 15, the effects, every tick"),
    ("engine/src/game_seam/rows.rs", "Network", 1, "the game rows (results, timers, rounds, policy), every tick"),
];

/// `const NAME: u32 = 0x...;` over one file's bytes.
fn const_matches(b: &[u8]) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = find(b, i, b"const") {
        i = k + 1;
        if k > 0 && is_word(b[k - 1]) {
            continue;
        }
        let mut s = Sc::at(b, k + 5);
        if !s.ws() {
            continue;
        }
        if !s.peek().is_some_and(|c| c.is_ascii_uppercase()) {
            continue;
        }
        let name = s.run(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_');
        s.ws();
        if !s.lit(":") {
            continue;
        }
        s.ws();
        if !s.lit("u32") {
            continue;
        }
        s.ws();
        if !s.lit("=") {
            continue;
        }
        s.ws();
        if !s.lit("0x") {
            continue;
        }
        let h = s.run(is_hex_us);
        if h.is_empty() {
            continue;
        }
        s.ws();
        if !s.lit(";") {
            continue;
        }
        if let Some(v) = hexv(&text(h)) {
            out.push((text(name), v));
        }
    }
    out
}

fn const_map(files: &[String]) -> Result<HashMap<String, u64>> {
    let mut out = HashMap::new();
    for f in files {
        for (n, v) in const_matches(&read_rw(f)?) {
            out.entry(n).or_insert(v);
        }
    }
    Ok(out)
}

/// Every address a `GUEST_CALLS` or `ADDRESSES` array lists: the lift keeps these (`calls_guest_at`).
fn guest_calls(files: &[String], consts: &HashMap<String, u64>) -> Result<HashSet<u64>> {
    let mut out = HashSet::new();
    for f in files {
        let b = read_rw(f)?;
        let mut i = 0;
        while i < b.len() {
            let name = if b[i..].starts_with(b"GUEST_CALLS") {
                "GUEST_CALLS"
            } else if b[i..].starts_with(b"ADDRESSES") {
                "ADDRESSES"
            } else {
                i += 1;
                continue;
            };
            if i > 0 && is_word(b[i - 1]) {
                i += 1;
                continue;
            }
            let mut s = Sc::at(&b, i + name.len());
            s.ws();
            if !s.lit(":") {
                i += 1;
                continue;
            }
            s.run(|c| c != b'=');
            if !s.lit("=") {
                i += 1;
                continue;
            }
            s.ws();
            s.lit("&");
            if !s.lit("[") {
                i += 1;
                continue;
            }
            let Some(end) = find(&b, s.p, b"];") else {
                i += 1;
                continue;
            };
            let body = &b[s.p..end];
            let mut k = 0;
            while k < body.len() {
                if body[k..].starts_with(b"0x") {
                    let mut t = Sc::at(body, k + 2);
                    if !t.run(is_hex_us).is_empty() {
                        if let Some(a) = hexv(&text(&body[k..t.p]))
                            && a != 0
                        {
                            out.insert(a);
                        }
                        k = t.p;
                        continue;
                    }
                }
                if body[k].is_ascii_uppercase() {
                    let mut t = Sc::at(body, k + 1);
                    let run = t.run(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_' || c == b':');
                    let mut keep = run.len();
                    while keep > 0 && run[keep - 1] == b':' {
                        keep -= 1;
                    }
                    if keep > 0 {
                        let tok = text(&body[k..k + 1 + keep]);
                        let tok = tok.rsplit("::").next().unwrap_or(&tok).to_string();
                        let a = if tok.starts_with("0x") { hexv(&tok) } else { consts.get(&tok).copied() };
                        if let Some(a) = a
                            && a != 0
                        {
                            out.insert(a);
                        }
                        k += 1 + keep;
                        continue;
                    }
                }
                k += 1;
            }
            i = end;
        }
    }
    Ok(out)
}

/// (line, name, token) for each of the three shapes a declaring file uses.
fn decl_matches(b: &[u8]) -> Vec<(usize, String, String)> {
    fn token(s: &mut Sc<'_>) -> String {
        text(s.run(|c| is_word(c) || c == b':'))
    }
    let mut out = Vec::new();

    // `callee(TOKEN, "name"` and `declared(TOKEN, "name"`.
    let mut i = 0;
    while i < b.len() {
        let w = if b[i..].starts_with(b"callee(") {
            "callee("
        } else if b[i..].starts_with(b"declared(") {
            "declared("
        } else {
            i += 1;
            continue;
        };
        if i > 0 && is_word(b[i - 1]) {
            i += 1;
            continue;
        }
        let mut s = Sc::at(b, i + w.len());
        s.ws();
        let tok = token(&mut s);
        s.ws();
        if tok.is_empty() || !s.lit(",") {
            i += 1;
            continue;
        }
        s.ws();
        if !s.lit("\"") {
            i += 1;
            continue;
        }
        let name = text(s.run(|c| c != b'"'));
        if !s.lit("\"") {
            i += 1;
            continue;
        }
        out.push((line_of(b, i), name, tok));
        i = s.p;
    }

    // `entry: TOKEN, name: "name"`.
    let mut i = 0;
    while let Some(k) = find(b, i, b"entry:") {
        let mut s = Sc::at(b, k + 6);
        s.ws();
        let tok = token(&mut s);
        s.ws();
        let ok = !tok.is_empty() && s.lit(",") && {
            s.ws();
            s.lit("name:")
        } && {
            s.ws();
            s.lit("\"")
        };
        if !ok {
            i = k + 1;
            continue;
        }
        let name = text(s.run(|c| c != b'"'));
        if !s.lit("\"") {
            i = k + 1;
            continue;
        }
        out.push((line_of(b, k), name, tok));
        i = s.p;
    }

    // `(0x..., "name")`.
    let mut i = 0;
    while let Some(k) = find(b, i, b"(") {
        let mut s = Sc::at(b, k + 1);
        s.ws();
        let tok = if s.lit("0x") {
            let h = s.run(is_hex_us);
            if h.is_empty() { None } else { Some(format!("0x{}", text(h))) }
        } else {
            None
        };
        let m = tok.and_then(|tok| {
            s.ws();
            if !s.lit(",") {
                return None;
            }
            s.ws();
            if !s.lit("\"") {
                return None;
            }
            let name = s.run(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
            if name.is_empty() || !s.lit("\"") {
                return None;
            }
            s.ws();
            if !s.lit(")") {
                return None;
            }
            Some((text(name), tok))
        });
        match m {
            Some((name, tok)) => {
                out.push((line_of(b, k), name, tok));
                i = s.p;
            }
            None => i = k + 1,
        }
    }
    out
}

/// (file, line, name, address) from each declaring file.
fn declared_callees(consts: &HashMap<String, u64>) -> Result<Vec<(String, usize, String, u64)>> {
    let mut out = Vec::new();
    for (f, ..) in DECL_FILES {
        for (ln, name, tok) in decl_matches(&read_rw(f)?) {
            out.push((f.to_string(), ln, name, tok));
        }
    }
    let mut res = Vec::new();
    let mut seen: HashSet<(String, u64)> = HashSet::new();
    for (f, ln, name, tok) in out {
        let tok = tok.rsplit("::").next().unwrap_or(&tok).to_string();
        let is_hex = tok.len() > 2 && tok.starts_with("0x") && tok.bytes().skip(2).all(is_hex_us);
        let addr = if is_hex { hexv(&tok) } else { consts.get(&tok).copied() };
        let Some(addr) = addr else { continue };
        if addr == 0 || !(0x1000 <= addr && addr < 0x0033_0000) {
            continue;
        }
        if !seen.insert((f.clone(), addr)) {
            continue;
        }
        res.push((f, ln, name, addr));
    }
    Ok(res)
}

type CalloutRow = (String, usize, String, u64, String);

fn callout_findings(files: &[String], table: Option<&PrunedTable>) -> Result<(Vec<CalloutRow>, Vec<Finding>)> {
    let consts = const_map(files)?;
    let callees = declared_callees(&consts)?;
    let kept = guest_calls(files, &consts)?;
    let mut rows = Vec::new();
    let mut stops = Vec::new();
    for (f, ln, name, addr) in callees {
        let (_, owner, tier, when) = *DECL_FILES.iter().find(|d| d.0 == f).ok_or_else(|| anyhow!("no declaring file {f}"))?;
        let Some(table) = table else {
            rows.push((f, ln, name, addr, "unchecked".to_string()));
            continue;
        };
        match pruned_lookup(table, addr) {
            None => rows.push((f, ln, name, addr, "lifted".to_string())),
            Some(r) if r.0 == addr && table.roots.contains_key(&addr) => {
                rows.push((f, ln, name, addr, format!("rust:{}", table.roots[&addr].0)));
            }
            Some(_) if kept.contains(&addr) => {
                rows.push((f, ln, name, addr, "kept by GUEST_CALLS (image older than source)".to_string()));
            }
            Some(r) => {
                let base = f.rsplit('/').next().unwrap_or(&f).to_string();
                let belongs = table.roots.get(&r.2).map(|p| p.0.clone()).unwrap_or_else(|| "?".to_string());
                stops.push(Finding {
                    kind: "callout into left-out code",
                    tier,
                    site: format!("{addr:#x} {name} ({base}:{ln})"),
                    owner: owner.to_string(),
                    area: "callout".to_string(),
                    when: format!("{when}; the range {:#x}..{:#x} belongs to {belongs}", r.0, r.1),
                    sort: [tier as i64, 0, 0, 0, addr as i64],
                    maps: None,
                });
                rows.push((f, ln, name, addr, "STOP".to_string()));
            }
        }
    }
    Ok((rows, stops))
}

fn ledger_counts() -> Result<HashMap<String, u64>> {
    let b = read_rw("sim-bridge/seam-ledger.toml")?;
    let head = b"[callout_rows]\n";
    let mut out = HashMap::new();
    let mut from = 0;
    while let Some(k) = find(&b, from, head) {
        if k > 0 && b[k - 1] != b'\n' {
            from = k + 1;
            continue;
        }
        let start = k + head.len();
        let end = find(&b, start, b"\n[").unwrap_or(b.len());
        for line in text(&b[start..end]).split('\n') {
            let lb = line.as_bytes();
            let mut s = Sc::at(lb, 0);
            let key = s.run(is_word);
            if key.is_empty() {
                continue;
            }
            s.run(|c| c == b' ' || c == b'\t');
            if !s.lit("=") {
                continue;
            }
            s.run(|c| c == b' ' || c == b'\t');
            let d = s.run(|c| c.is_ascii_digit());
            if d.is_empty() {
                continue;
            }
            out.insert(text(key), text(d).parse().unwrap_or(0));
        }
        break;
    }
    Ok(out)
}

// ------------------------------------------------------------------ panic sites

/// Owner track by path.
const OWNERS: &[(&str, &str)] = &[
    ("sim-ai/", "AI"),
    ("sim-havok/", "Physics"),
    ("engine/src/havok", "Physics"),
    ("sim-collision/", "Physics"),
    ("sim-collision-bridge/", "Physics"),
    ("engine/src/sim_physics", "Physics"),
    ("sim-objects/", "Objects"),
    ("engine/src/sim_objects", "Objects"),
    ("sim-bridge/src/sim_object", "Objects"),
    ("sim-bridge/src/sim_vehicle", "Objects"),
    ("sim-bridge/src/sim_weapon", "Objects"),
    ("sim-players/", "Players"),
    ("engine/src/players", "Players"),
    ("engine/src/sim_seats", "Players"),
    ("sim-bridge/src/sim_seats", "Players"),
    ("sim-bridge/src/present", "Players"),
    ("sim-script/", "Scripts"),
    ("engine/src/hs_", "Scripts"),
    ("sim-effects/", "Effects"),
    ("engine/src/sim_effects", "Effects"),
    ("sim-bridge/src/sim_effects", "Effects"),
    ("engine/src/sim_lightmap", "Effects"),
    ("sim-bridge/src/sim_lightmap", "Effects"),
    ("sim-net/", "Network"),
    ("sim-bridge/src/net", "Network"),
    ("render-bridge/", "Render"),
    ("native-render/", "Render"),
    ("engine/src/render", "Render"),
    ("sim-anim/", "Objects"),
    ("engine/src/sim_anim", "Objects"),
    ("sim-sound/", "Effects"),
];

/// (path substring, message substring, tier, fires-when). First match wins.
const WHEN: &[(&str, &str, usize, &str)] = &[
    ("havok_shell.rs", "island solve", 1, "an island's solve declines (a constraint the Rust solver lacks); a match with rolling bodies; frequency not measured"),
    ("havok_agent.rs", "type 0x16", 4, "a type 0x16 agent detaches from its shapes: a body destroyed mid-contact"),
    ("havok_agent.rs", "destroy virtual", 4, "an agent class outside the fourteen tables: a new body pair kind"),
    ("havok_agent.rs", "deleting destructor", 4, "an agent class outside the eleven tables"),
    ("havok_agent.rs", "remove of the half", 4, "the contact manager's constraint removal declines"),
    ("havok_agent.rs", "remove of the contact", 4, "the world's constraint removal declines"),
    ("havok_agent.rs", "last reference", 4, "a body drops its last reference to a contact constraint (Halo callbacks)"),
    ("havok_agent.rs", "heap flag", 4, "a contact constraint with the heap flag set"),
    ("havok_array.rs", "action", 4, "an island holds an action class the image does not have"),
    ("havok_array.rs", "scratch virtual", 4, "a constraint class outside the seven"),
    ("hs_runtime/builtins.rs", "", 3, "see the hs builtin rows"),
    ("sim_lightmap/mod.rs", "", 1, "an object lit by a lightmap record the Rust sample declines"),
    ("sim-ai/src/l2.rs", "", 2, "a perception kind beyond the nine-row table: AI sees an unusual target"),
    ("sim-ai/src/actors.rs", "", 2, "a perception kind beyond the nine-row table: AI sees an unusual target"),
    ("sim-ai/src/perception.rs", "", 2, "an AI perception pairing the port does not do (0x25d020)"),
    ("sim-ai/src/x/unit.rs", "", 2, "an AI unit read before the object body (0x10f8f0)"),
    ("sim-bridge/src/net_world.rs", "", 1, "a network entity type with no store writer (MP, join or co-op)"),
];

fn owner_of(f: &str) -> &'static str {
    for (p, o) in OWNERS {
        if f.starts_with(p) {
            return *o;
        }
    }
    for (p, o) in OWNERS {
        if f.contains(p.trim_end_matches('/')) {
            return *o;
        }
    }
    "?"
}

/// The text between a macro's parentheses, from just after the opening one.
fn macro_args(b: &[u8], i: usize) -> &[u8] {
    let mut d = 1;
    let mut j = i;
    while d != 0 && j < b.len() {
        match b[j] {
            b'(' => d += 1,
            b')' => d -= 1,
            _ => {}
        }
        j += 1;
    }
    if j == 0 || j - 1 < i { &b[i.min(b.len())..i.min(b.len())] } else { &b[i..j - 1] }
}

/// A `panic!(`, `unimplemented!(`, `todo!(` or `gap!(` at `i`: its name and the end of the opener.
fn macro_at(b: &[u8], i: usize) -> Option<(&'static str, usize)> {
    if i > 0 && (is_word(b[i - 1]) || b[i - 1] == b':') {
        return None;
    }
    let i2 = if b[i..].starts_with(b"crate::") { i + 7 } else { i };
    for name in ["panic", "unimplemented", "todo", "gap"] {
        if b[i2..].starts_with(name.as_bytes()) {
            let mut s = Sc::at(b, i2 + name.len());
            if s.lit("!") {
                s.ws();
                if s.lit("(") {
                    return Some((name, s.p));
                }
            }
            return None;
        }
    }
    None
}

/// Every panic!/unimplemented!/todo!/gap! outside tests: (file, line, macro, text).
fn panic_sites(files: &[String]) -> Result<Vec<(String, usize, &'static str, String)>> {
    let mut sites = Vec::new();
    for f in files {
        if is_test_path(f) {
            continue;
        }
        let s = read_rw(f)?;
        let cut = find(&s, 0, b"#[cfg(test)]");
        for i in 0..s.len() {
            if !matches!(s[i], b'c' | b'p' | b'u' | b't' | b'g') {
                continue;
            }
            let Some((mac, end)) = macro_at(&s, i) else { continue };
            if cut.is_some_and(|c| i > c) {
                continue;
            }
            // Skip the macro definition's own body and a `macro_rules! gap`.
            if mac == "gap" && s[i.saturating_sub(20)..i].ends_with(b"macro_rules! ") {
                continue;
            }
            let txt = text(macro_args(&s, end)).split_whitespace().collect::<Vec<_>>().join(" ");
            sites.push((f.clone(), line_of(&s, i), mac, txt));
        }
    }
    Ok(sites)
}

fn has_gap_word(l: &str) -> bool {
    let b = l.as_bytes();
    let mut i = 0;
    while let Some(k) = find(b, i, b"gap") {
        let before = k == 0 || !is_word(b[k - 1]);
        let after = k + 3 >= b.len() || !is_word(b[k + 3]);
        if before && after {
            return true;
        }
        i = k + 1;
    }
    false
}

fn gap_kw(txt: &str) -> bool {
    let l = txt.to_lowercase();
    ["not ported", "no rust", "named stop", "unported", "not yet", "port it", "no body", "no lifted", "unhandled", "unsupported"]
        .iter()
        .any(|k| l.contains(k))
        || has_gap_word(&l)
}

fn classify(site: &(String, usize, &'static str, String)) -> Option<&'static str> {
    let (f, _ln, mac, txt) = site;
    if *mac == "gap" && f.ends_with("cx.rs") {
        return None; // the macro body itself
    }
    if *mac == "gap" || (*mac == "panic" && txt.contains("sim-ai gap") && !txt.contains("$name")) {
        return Some("named gap");
    }
    if *mac == "panic" && gap_kw(txt) {
        return Some("named gap");
    }
    if *mac == "unimplemented"
        && ["<cause>", "{cause}", "{why}", "declined", "refus", "{gap}", "{call}: {cause}"].iter().any(|k| txt.contains(k))
    {
        return Some("declined case");
    }
    Some("guard")
}

fn panic_findings(sites: &[(String, usize, &'static str, String)]) -> (Vec<Finding>, HashMap<&'static str, usize>) {
    let mut out = Vec::new();
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for site in sites {
        let Some(k) = classify(site) else { continue };
        *counts.entry(k).or_default() += 1;
        if k != "named gap" {
            continue;
        }
        let (f, ln, _mac, txt) = site;
        if f.ends_with("hs_runtime/builtins.rs") {
            continue; // the hs builtin rows carry it
        }
        let (mut tier, mut when) = (4, "a case the port declines");
        for (p, mt, t, w) in WHEN {
            if f.contains(p) && txt.contains(mt) {
                tier = *t;
                when = *w;
                break;
            }
        }
        out.push(Finding {
            kind: "named gap panic",
            tier,
            site: format!("{f}:{ln} {}", txt.chars().take(70).collect::<String>()),
            owner: owner_of(f).to_string(),
            area: "panic".to_string(),
            when: when.to_string(),
            // Python's per-process string hash broke ties here; the file order does.
            sort: [tier as i64, 0, 0, 0, 0],
            maps: None,
        });
    }
    (out, counts)
}

// --------------------------------------------------------------------- report

fn md_table(rows: &[Vec<String>], head: &[&str]) -> String {
    let mut lines = vec![
        format!("| {} |", head.join(" | ")),
        format!("|{}|", head.iter().map(|_| "---").collect::<Vec<_>>().join("|")),
    ];
    for r in rows {
        lines.push(format!("| {} |", r.iter().map(|c| c.replace('|', "/")).collect::<Vec<_>>().join(" | ")));
    }
    lines.join("\n")
}

/// `json.dumps` string, `ensure_ascii` style.
fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
            c if (' '..='~').contains(&c) => o.push(c),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    let _ = write!(o, "\\u{u:04x}");
                }
            }
        }
    }
    o.push('"');
    o
}

/// The findings as `json.dumps({"findings": ...}, indent=1)`.
fn findings_json(findings: &[Finding]) -> String {
    let mut o = String::from("{\n \"findings\": ");
    if findings.is_empty() {
        o.push_str("[]");
    } else {
        o.push_str("[\n");
        for (n, f) in findings.iter().enumerate() {
            let sort = f.sort.iter().map(|v| format!("    {v}")).collect::<Vec<_>>().join(",\n");
            let mut fields = vec![
                format!("   \"kind\": {}", json_str(f.kind)),
                format!("   \"tier\": {}", f.tier),
                format!("   \"site\": {}", json_str(&f.site)),
                format!("   \"owner\": {}", json_str(&f.owner)),
                format!("   \"area\": {}", json_str(&f.area)),
                format!("   \"when\": {}", json_str(&f.when)),
                format!("   \"sort\": [\n{sort}\n   ]"),
            ];
            if let Some(maps) = &f.maps {
                if maps.is_empty() {
                    fields.push("   \"maps\": []".to_string());
                } else {
                    let items = maps.iter().map(|m| format!("    {}", json_str(m))).collect::<Vec<_>>().join(",\n");
                    fields.push(format!("   \"maps\": [\n{items}\n   ]"));
                }
            }
            o.push_str("  {\n");
            o.push_str(&fields.join(",\n"));
            o.push_str("\n  }");
            o.push_str(if n + 1 < findings.len() { ",\n" } else { "\n" });
        }
        o.push_str(" ]");
    }
    o.push_str("\n}");
    o
}

/// The image's modification time as `%Y-%m-%d %H:%M` local time, through `date`.
fn mtime_text(path: &str) -> String {
    let secs = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let Some(secs) = secs else { return "unknown".to_string() };
    let fmt = "+%Y-%m-%d %H:%M";
    for args in [vec!["-r".to_string(), secs.to_string(), fmt.to_string()], vec!["-d".to_string(), format!("@{secs}"), fmt.to_string()]] {
        if let Ok(o) = Command::new("date").args(&args).output()
            && o.status.success()
        {
            return String::from_utf8_lossy(&o.stdout).trim().to_string();
        }
    }
    secs.to_string()
}

pub fn run(args: &[String]) -> Result<bool> {
    let as_json = args.iter().any(|a| a == "--json");
    let files = git_files();
    let specs = native_specs()?;
    let hook = hooked()?;
    let disc = std::env::var("H2_DISC").ok().filter(|d| !d.is_empty());
    let have_disc = disc.as_deref().is_some_and(|d| Path::new(d).exists());
    let hs = if have_disc { Some(hs_gaps(&specs, &hook)?) } else { None };
    let image = std::env::var("H2_IMAGE_LIB").unwrap_or_else(|_| DEFAULT_IMAGE.to_string());
    let table = pruned_table(&image)?;

    let mut findings = hs_findings(hs.as_ref().map(|h| &h.0));
    let (rows, stops) = callout_findings(&files, table.as_ref())?;
    findings.extend(stops);
    let (pf, pcounts) = panic_findings(&panic_sites(&files)?);
    findings.extend(pf);
    findings.sort_by_key(|f| f.sort);

    if as_json {
        println!("{}", findings_json(&findings));
        return Ok(true);
    }

    let head = std::env::var("H2_CENSUS_COMMIT").unwrap_or_else(|_| "the working tree".to_string());
    println!("# Crash census at {head}\n");
    println!("## Static part\n");
    let count = |k: &str| pcounts.get(k).copied().unwrap_or(0);
    let s = |x: &dyn std::fmt::Display| x.to_string();
    println!(
        "{}",
        md_table(
            &[
                vec![s(&"hs: evaluators with a Rust body"), s(&specs.len())],
                vec![s(&"hs: HOOKED (run in the guest)"), s(&hook.len())],
                vec![s(&"hs: retail evaluator range"), format!("{:#x}..{:#x}", RETAIL.0, RETAIL.1)],
                vec![s(&"callouts declared (rows read)"), s(&rows.len())],
                vec![s(&"callout ledger lines"), s(&ledger_counts()?.values().sum::<u64>())],
                vec![s(&"panic sites: named gap"), s(&count("named gap"))],
                vec![s(&"panic sites: declined case"), s(&count("declined case"))],
                vec![s(&"panic sites: invariant guard"), s(&count("guard"))],
            ],
            &["what", "count"],
        )
    );
    println!();
    if let Some(t) = &table {
        println!(
            "Pruned table: {} roots, {} ranges, from `{image}` (built {}).\n",
            t.roots.len(),
            t.ranges.len(),
            mtime_text(&image)
        );
        let mut c: BTreeMap<String, usize> = BTreeMap::new();
        for r in &rows {
            let st = r.4.split(':').next().unwrap_or("");
            let st = st.split(" (").next().unwrap_or("");
            *c.entry(st.to_string()).or_default() += 1;
        }
        let parts: Vec<String> = c.iter().map(|(k, v)| format!("{k} {v}")).collect();
        println!("Declared callouts by state: {}\n", parts.join(", "));
    } else {
        println!("No pruned table at `{image}` (set `$H2_IMAGE_LIB`); callouts unchecked.\n");
    }
    match &hs {
        None => println!("No `$H2_DISC`: the per-map hs reach is not computed.\n"),
        Some((gaps, reach)) => {
            println!("hs gap evaluators reached by some map: {}.\n", gaps.len());
            let parts: Vec<String> = reach
                .iter()
                .map(|(k, v)| format!("{k} {}", v.map_or("None".to_string(), |n| n.to_string())))
                .collect();
            println!("Maps read: {}\n", parts.join(", "));
        }
    }

    println!("## Ranked findings\n");
    let rows_out: Vec<Vec<String>> = findings
        .iter()
        .enumerate()
        .map(|(n, f)| {
            vec![(n + 1).to_string(), f.site.clone(), f.kind.to_string(), f.owner.clone(), format!("{}: {}", TIERS[f.tier], f.when)]
        })
        .collect();
    println!("{}", md_table(&rows_out, &["rank", "site", "kind", "owner", "fires when"]));
    println!();
    if table.is_some() {
        println!("## Declared callouts that are Rust-owned entries\n");
        let r_rows: Vec<Vec<String>> = rows
            .iter()
            .filter(|r| r.4.starts_with("rust:"))
            .map(|r| vec![format!("{:#x}", r.3), r.2.clone(), r.4[5..].to_string(), r.0.rsplit('/').next().unwrap_or(&r.0).to_string()])
            .collect();
        println!("{}", md_table(&r_rows, &["entry", "callee", "owning point", "declared in"]));
    }
    Ok(true)
}
