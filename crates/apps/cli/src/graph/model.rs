//! The graph's data: what `h2 graph build` writes and the queries read.
//!
//! [`Model`] is plain rows. [`Model::to_sql`] turns it into a script for the
//! `sqlite3` tool (no SQLite crate: the tool ships with macOS and every CI
//! image, and the queries run in memory over the loaded rows).
//! [`Model::load`] reads a database back with `sqlite3 -json`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// Bumped when a table or column changes.
pub const SCHEMA_VERSION: u32 = 4;

/// Who runs a function in the current boot plans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// Lifted from the retail code and compiled.
    Lifted,
    /// Replaced: Rust runs in its place (a `replaces_guest_at` entry).
    Rust,
    /// Left out of the lift: reachable only through replaced code.
    Dropped,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Lifted => "lifted",
            Side::Rust => "rust",
            Side::Dropped => "dropped",
        }
    }
    pub fn parse(s: &str) -> Side {
        match s {
            "rust" => Side::Rust,
            "dropped" => Side::Dropped,
            _ => Side::Lifted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Func {
    pub addr: u32,
    /// One past the last byte of the function's control flow.
    pub end: u32,
    pub bytes: u32,
    pub section: String,
    /// How the analyser found it.
    pub source: String,
    /// A point or library name, or empty.
    pub name: String,
    pub side: Side,
    /// XDK or CRT library code (named by `h2 symbols`, or between two such
    /// functions): left out of clusters, `core` and `vital`.
    pub library: bool,
}

/// `call`, `tail`, `branch`, `switch` (direct transfers), `ref` (the
/// function's code holds the callee's address), `vtable` (it names a table
/// whose slot holds the callee), `address_taken` (it holds an address inside
/// a table of code pointers that stores the callee), `indirect` (a call
/// through a constant table or variable that resolves to the callee) and
/// `declared` (a Rust port's feature declares the callee as a guest call).
pub const DIRECT_KINDS: &[&str] = &["call", "tail", "branch", "switch"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: u32,
    pub to: u32,
    pub kind: String,
    /// The first instruction that makes the edge.
    pub site: u32,
    pub n: u32,
}

impl Edge {
    pub fn is_direct(&self) -> bool {
        DIRECT_KINDS.contains(&self.kind.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indirect {
    pub from: u32,
    pub site: u32,
    /// `vtable`, `field`, `variable`, `table` or `unresolved`.
    pub via: String,
    /// The pointer global or variable (0 when unresolved).
    pub global: u32,
    /// The slot or field offset.
    pub off: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acc {
    pub func: u32,
    /// The address, or the pointer global when `ptr`.
    pub base: u32,
    pub off: i32,
    /// `[[base] + off]` rather than `[base]`.
    pub ptr: bool,
    pub size: u32,
    pub read: bool,
    pub write: bool,
    pub indexed: bool,
    pub site: u32,
    pub n: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub addr: u32,
    /// Bytes, or 0 when not known.
    pub size: u32,
    /// `global`, `const`, `sim-bridge` or `doc`.
    pub kind: String,
    pub doc: String,
}

/// What stands in for an address: a hook, a replacement, a declared guest
/// callee or a host answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerRow {
    pub addr: u32,
    /// `rust` (replaced), `hook` (observed or wrapped, still lifted),
    /// `guest_call` (a lifted function Rust calls), `host` (the host layer
    /// answers).
    pub side: String,
    pub point: String,
    pub feature: String,
    pub label: String,
    pub kind: String,
    pub source: String,
}

/// One memory access, call, jump, switch or return of a lifted function,
/// with the locations the value-set analysis gives its address or target
/// (docs/recompiler/locate/locate.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub func: u32,
    pub site: u32,
    /// `load`, `store`, `call`, `jump`, `switch` or `return`.
    pub op: String,
    pub bytes: u32,
    /// `resolved` or `residue`.
    pub verdict: String,
    /// A resolved site's class (`absolute`, `indexed`, `frame`, `tls`,
    /// `code`, `kernel`, `mixed`), or empty.
    pub class: String,
    /// A residue site's reason (`locate::Reason::name`), or empty.
    pub reason: String,
    /// The analysis's value: `base+interval` pairs, or `top(reason)`.
    pub value: String,
}

/// The live in of a lifted function Rust calls: what a call into it from
/// Rust must set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveIn {
    pub addr: u32,
    /// Registers it reads before writing (space separated).
    pub regs: String,
    /// Registers that may be read: they reach a callee the analysis could
    /// not resolve, or a restore from a frame it lost.
    pub maybe: String,
    /// Flags, XMM registers and x87 state it reads.
    pub other: String,
    /// It reads its stack arguments.
    pub args: bool,
}

/// What `h2 graph clusters` and `core` compute for a function.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Metrics {
    /// The community (1 and up, the largest first); 0 until `clusters` runs.
    pub cluster: u32,
    /// The k-core number over the undirected call graph.
    pub kcore: u32,
    /// Betweenness over the directed edges, times 1000 (rounded).
    pub between: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Model {
    pub meta: BTreeMap<String, String>,
    pub funcs: BTreeMap<u32, Func>,
    pub edges: Vec<Edge>,
    pub indirect: Vec<Indirect>,
    pub accesses: Vec<Acc>,
    pub regions: Vec<Region>,
    pub owners: Vec<OwnerRow>,
    pub analysis: BTreeMap<u32, Metrics>,
    pub locations: Vec<Location>,
    pub live_in: Vec<LiveIn>,
}

const SCHEMA: &str = "
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE functions(addr INTEGER PRIMARY KEY, stop INTEGER NOT NULL, bytes INTEGER NOT NULL,
  section TEXT NOT NULL, source TEXT NOT NULL, name TEXT NOT NULL, side TEXT NOT NULL, lib INTEGER NOT NULL);
CREATE TABLE calls(caller INTEGER NOT NULL, callee INTEGER NOT NULL, kind TEXT NOT NULL,
  site INTEGER NOT NULL, n INTEGER NOT NULL, PRIMARY KEY(caller, callee, kind));
CREATE INDEX calls_callee ON calls(callee);
CREATE TABLE indirect_calls(caller INTEGER NOT NULL, site INTEGER NOT NULL, via TEXT NOT NULL,
  global INTEGER NOT NULL, disp INTEGER NOT NULL);
CREATE INDEX indirect_caller ON indirect_calls(caller);
CREATE TABLE accesses(func INTEGER NOT NULL, base INTEGER NOT NULL, disp INTEGER NOT NULL,
  ptr INTEGER NOT NULL, size INTEGER NOT NULL, rd INTEGER NOT NULL, wr INTEGER NOT NULL,
  arr INTEGER NOT NULL, site INTEGER NOT NULL, n INTEGER NOT NULL);
CREATE INDEX accesses_base ON accesses(base);
CREATE INDEX accesses_func ON accesses(func);
CREATE TABLE regions(name TEXT NOT NULL, addr INTEGER NOT NULL, size INTEGER NOT NULL,
  kind TEXT NOT NULL, doc TEXT NOT NULL);
CREATE INDEX regions_addr ON regions(addr);
CREATE TABLE owners(addr INTEGER NOT NULL, side TEXT NOT NULL, point TEXT NOT NULL,
  feature TEXT NOT NULL, label TEXT NOT NULL, kind TEXT NOT NULL, source TEXT NOT NULL);
CREATE INDEX owners_addr ON owners(addr);
CREATE TABLE analysis(addr INTEGER PRIMARY KEY, cluster INTEGER NOT NULL, kcore INTEGER NOT NULL,
  betw INTEGER NOT NULL);
CREATE TABLE locations(func INTEGER NOT NULL, site INTEGER NOT NULL, op TEXT NOT NULL,
  bytes INTEGER NOT NULL, verdict TEXT NOT NULL, class TEXT NOT NULL, reason TEXT NOT NULL,
  value TEXT NOT NULL);
CREATE INDEX locations_func ON locations(func);
CREATE INDEX locations_reason ON locations(reason);
CREATE TABLE live_in(addr INTEGER PRIMARY KEY, regs TEXT NOT NULL, maybe TEXT NOT NULL,
  other TEXT NOT NULL, args INTEGER NOT NULL);
";

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

impl Model {
    /// The SQL that creates the database: one transaction.
    pub fn to_sql(&self) -> String {
        let mut s = String::new();
        s.push_str("PRAGMA journal_mode=OFF;\nPRAGMA synchronous=OFF;\nBEGIN;\n");
        s.push_str(SCHEMA);
        let mut meta = self.meta.clone();
        meta.insert("schema".into(), SCHEMA_VERSION.to_string());
        for (k, v) in &meta {
            let _ = writeln!(s, "INSERT INTO meta VALUES({},{});", q(k), q(v));
        }
        for f in self.funcs.values() {
            let _ = writeln!(
                s,
                "INSERT INTO functions VALUES({},{},{},{},{},{},{},{});",
                f.addr,
                f.end,
                f.bytes,
                q(&f.section),
                q(&f.source),
                q(&f.name),
                q(f.side.name()),
                u8::from(f.library)
            );
        }
        for e in &self.edges {
            let _ = writeln!(s, "INSERT INTO calls VALUES({},{},{},{},{});", e.from, e.to, q(&e.kind), e.site, e.n);
        }
        for i in &self.indirect {
            let _ = writeln!(s, "INSERT INTO indirect_calls VALUES({},{},{},{},{});", i.from, i.site, q(&i.via), i.global, i.off);
        }
        for a in &self.accesses {
            let _ = writeln!(
                s,
                "INSERT INTO accesses VALUES({},{},{},{},{},{},{},{},{},{});",
                a.func,
                a.base,
                a.off,
                u8::from(a.ptr),
                a.size,
                u8::from(a.read),
                u8::from(a.write),
                u8::from(a.indexed),
                a.site,
                a.n
            );
        }
        for r in &self.regions {
            let _ = writeln!(s, "INSERT INTO regions VALUES({},{},{},{},{});", q(&r.name), r.addr, r.size, q(&r.kind), q(&r.doc));
        }
        for o in &self.owners {
            let _ = writeln!(
                s,
                "INSERT INTO owners VALUES({},{},{},{},{},{},{});",
                o.addr,
                q(&o.side),
                q(&o.point),
                q(&o.feature),
                q(&o.label),
                q(&o.kind),
                q(&o.source)
            );
        }
        s.push_str(&self.analysis_inserts());
        s.push_str(&self.location_inserts());
        s.push_str("COMMIT;\n");
        s
    }

    /// The `locations` and `live_in` rows.
    pub fn location_inserts(&self) -> String {
        let mut s = String::new();
        for l in &self.locations {
            let _ = writeln!(
                s,
                "INSERT INTO locations VALUES({},{},{},{},{},{},{},{});",
                l.func,
                l.site,
                q(&l.op),
                l.bytes,
                q(&l.verdict),
                q(&l.class),
                q(&l.reason),
                q(&l.value)
            );
        }
        for l in &self.live_in {
            let _ = writeln!(s, "INSERT INTO live_in VALUES({},{},{},{},{});", l.addr, q(&l.regs), q(&l.maybe), q(&l.other), u8::from(l.args));
        }
        s
    }

    fn analysis_inserts(&self) -> String {
        let mut s = String::new();
        for (a, x) in &self.analysis {
            let _ = writeln!(s, "INSERT INTO analysis VALUES({a},{},{},{});", x.cluster, x.kcore, x.between);
        }
        s
    }

    /// Replaces the `analysis` table of the database at `path` with this
    /// model's (what `clusters` and `core` write back).
    pub fn save_analysis(&self, path: &Path) -> Result<()> {
        let sql = format!("BEGIN;\nDELETE FROM analysis;\n{}COMMIT;\n", self.analysis_inserts());
        let mut child = Command::new("sqlite3")
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("running sqlite3 (it ships with macOS; install it elsewhere)")?;
        child.stdin.take().context("sqlite3 stdin")?.write_all(sql.as_bytes())?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("sqlite3 failed: {}", String::from_utf8_lossy(&out.stderr));
        }
        Ok(())
    }

    /// Writes the database at `path`, replacing one that is there.
    pub fn write(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = path.with_extension("db.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut child = Command::new("sqlite3")
            .arg(&tmp)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("running sqlite3 (it ships with macOS; install it elsewhere)")?;
        let sql = self.to_sql();
        child.stdin.take().context("sqlite3 stdin")?.write_all(sql.as_bytes())?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&tmp);
            bail!("sqlite3 failed: {}", String::from_utf8_lossy(&out.stderr));
        }
        std::fs::rename(&tmp, path).with_context(|| format!("moving the database to {}", path.display()))?;
        Ok(())
    }

    /// Reads the database at `path`.
    pub fn load(path: &Path) -> Result<Model> {
        if !path.is_file() {
            bail!("no graph database at {} (h2 graph build <xbe|iso>)", path.display());
        }
        let mut m = Model::default();
        for r in rows(path, "SELECT key, value FROM meta")? {
            m.meta.insert(s(&r, "key"), s(&r, "value"));
        }
        if m.meta.get("schema").map(String::as_str) != Some(&SCHEMA_VERSION.to_string()) {
            bail!("{} is a different graph schema; rebuild it (h2 graph build)", path.display());
        }
        for r in rows(path, "SELECT addr, stop, bytes, section, source, name, side, lib FROM functions")? {
            let f = Func {
                addr: n(&r, "addr"),
                end: n(&r, "stop"),
                bytes: n(&r, "bytes"),
                section: s(&r, "section"),
                source: s(&r, "source"),
                name: s(&r, "name"),
                side: Side::parse(&s(&r, "side")),
                library: n(&r, "lib") != 0,
            };
            m.funcs.insert(f.addr, f);
        }
        for r in rows(path, "SELECT caller, callee, kind, site, n FROM calls")? {
            m.edges.push(Edge { from: n(&r, "caller"), to: n(&r, "callee"), kind: s(&r, "kind"), site: n(&r, "site"), n: n(&r, "n") });
        }
        for r in rows(path, "SELECT caller, site, via, global, disp FROM indirect_calls")? {
            m.indirect.push(Indirect { from: n(&r, "caller"), site: n(&r, "site"), via: s(&r, "via"), global: n(&r, "global"), off: i(&r, "disp") });
        }
        for r in rows(path, "SELECT func, base, disp, ptr, size, rd, wr, arr, site, n FROM accesses")? {
            m.accesses.push(Acc {
                func: n(&r, "func"),
                base: n(&r, "base"),
                off: i(&r, "disp"),
                ptr: n(&r, "ptr") != 0,
                size: n(&r, "size"),
                read: n(&r, "rd") != 0,
                write: n(&r, "wr") != 0,
                indexed: n(&r, "arr") != 0,
                site: n(&r, "site"),
                n: n(&r, "n"),
            });
        }
        for r in rows(path, "SELECT name, addr, size, kind, doc FROM regions")? {
            m.regions.push(Region { name: s(&r, "name"), addr: n(&r, "addr"), size: n(&r, "size"), kind: s(&r, "kind"), doc: s(&r, "doc") });
        }
        for r in rows(path, "SELECT addr, side, point, feature, label, kind, source FROM owners")? {
            m.owners.push(OwnerRow {
                addr: n(&r, "addr"),
                side: s(&r, "side"),
                point: s(&r, "point"),
                feature: s(&r, "feature"),
                label: s(&r, "label"),
                kind: s(&r, "kind"),
                source: s(&r, "source"),
            });
        }
        for r in rows(path, "SELECT func, site, op, bytes, verdict, class, reason, value FROM locations")? {
            m.locations.push(Location {
                func: n(&r, "func"),
                site: n(&r, "site"),
                op: s(&r, "op"),
                bytes: n(&r, "bytes"),
                verdict: s(&r, "verdict"),
                class: s(&r, "class"),
                reason: s(&r, "reason"),
                value: s(&r, "value"),
            });
        }
        for r in rows(path, "SELECT addr, regs, maybe, other, args FROM live_in")? {
            m.live_in.push(LiveIn { addr: n(&r, "addr"), regs: s(&r, "regs"), maybe: s(&r, "maybe"), other: s(&r, "other"), args: n(&r, "args") != 0 });
        }
        for r in rows(path, "SELECT addr, cluster, kcore, betw FROM analysis")? {
            m.analysis.insert(n(&r, "addr"), Metrics { cluster: n(&r, "cluster"), kcore: n(&r, "kcore"), between: r["betw"].as_u64().unwrap_or(0) });
        }
        Ok(m)
    }

    /// The name of the region at `addr`: an exact match, else the region whose
    /// known extent covers it.
    pub fn region_at(&self, addr: u32) -> Option<&Region> {
        let rank = |k: &str| match k {
            "global" => 0,
            "const" => 1,
            "sim-bridge" => 2,
            _ => 3,
        };
        let exact = self.regions.iter().filter(|r| r.addr == addr).min_by_key(|r| (rank(&r.kind), r.name.clone()));
        exact.or_else(|| {
            self.regions
                .iter()
                .filter(|r| r.size > 0 && (r.addr..r.addr.saturating_add(r.size)).contains(&addr))
                .min_by_key(|r| (rank(&r.kind), r.name.clone()))
        })
    }

    /// `name` of the region at `addr`, or the address in hex.
    pub fn region_name(&self, addr: u32) -> String {
        self.region_at(addr).map_or_else(|| format!("{addr:#010x}"), |r| r.name.clone())
    }

    /// A function's label for text: `0x00137fe0 name [side]`.
    pub fn fn_label(&self, addr: u32) -> String {
        match self.funcs.get(&addr) {
            Some(f) if !f.name.is_empty() => format!("{addr:#010x} {} [{}]", f.name, f.side.name()),
            Some(f) => format!("{addr:#010x} [{}]", f.side.name()),
            None => format!("{addr:#010x} [not a function]"),
        }
    }

    /// The function that contains `addr` (its entry, or inside its extent).
    pub fn function_containing(&self, addr: u32) -> Option<u32> {
        let (&start, f) = self.funcs.range(..=addr).next_back()?;
        (addr == start || addr < f.end).then_some(start)
    }
}

/// Runs `sql` and returns the rows as JSON objects.
fn rows(db: &Path, sql: &str) -> Result<Vec<Value>> {
    let out = Command::new("sqlite3")
        .arg("-json")
        .arg(db)
        .arg(sql)
        .output()
        .context("running sqlite3 (it ships with macOS; install it elsewhere)")?;
    if !out.status.success() {
        bail!("sqlite3 failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    parse_rows(&out.stdout)
}

/// The text `sqlite3 -json` prints: an array of objects, or nothing for no
/// rows.
pub fn parse_rows(text: &[u8]) -> Result<Vec<Value>> {
    if text.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    match serde_json::from_slice::<Value>(text)? {
        Value::Array(a) => Ok(a),
        other => bail!("unexpected sqlite3 output: {other}"),
    }
}

fn s(r: &Value, k: &str) -> String {
    r[k].as_str().unwrap_or_default().to_owned()
}
fn n(r: &Value, k: &str) -> u32 {
    r[k].as_i64().unwrap_or(0) as u32
}
fn i(r: &Value, k: &str) -> i32 {
    r[k].as_i64().unwrap_or(0) as i32
}
