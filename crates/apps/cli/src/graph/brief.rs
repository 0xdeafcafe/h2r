//! `h2 graph brief`: the one markdown page an agent ports a cluster from
//! (docs/apps/cli/translated-tier.md, "The brief"): its functions and names,
//! their disassembly, the cut with each far side marked Rust or lifted, the
//! globals they touch and the Rust ports that already exist.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{Result, bail};
use guest_layout::points::{self, Sig};
use iced_x86::{Decoder, DecoderOptions, Formatter, Instruction, IntelFormatter, OpKind, Register};
use serde_json::{Value, json};

use super::analysis;
use super::model::{Model, Side};
use super::query::{self, Report};

/// The most instructions printed for one function unless `--limit` says.
pub const DEFAULT_MAX_INSNS: usize = 4000;

/// The guest code bytes at `[va, va + len)`, or `None` where the image has
/// none (no image, or the zero-filled tail of a section).
pub type CodeBytes<'a> = &'a dyn Fn(u32, usize) -> Option<Vec<u8>>;

/// What a brief covers: a stored cluster, or one function with none.
#[derive(Debug, PartialEq, Eq)]
pub struct Scope {
    pub title: String,
    pub cluster: Option<u32>,
    pub members: BTreeSet<u32>,
}

/// `c3` or `3` is the stored cluster; an address or name is the cluster
/// holding that function, or the function alone when `h2 graph clusters`
/// has not placed it.
pub fn scope(m: &Model, spec: &str) -> Result<Scope> {
    let t = spec.trim();
    if let Some(id) = analysis::cluster_id(t) {
        let members: BTreeSet<u32> =
            m.analysis.iter().filter(|&(&a, x)| x.cluster == id && m.funcs.contains_key(&a)).map(|(&a, _)| a).collect();
        if members.is_empty() {
            bail!("no function is in cluster c{id} (run h2 graph clusters)");
        }
        return Ok(Scope { title: format!("cluster c{id}"), cluster: Some(id), members });
    }
    let f = query::resolve(m, t)?;
    match m.analysis.get(&f).map(|x| x.cluster).filter(|&c| c != 0) {
        Some(id) => {
            let mut s = scope(m, &format!("c{id}"))?;
            s.title = format!("cluster c{id}, holding {}", m.fn_label(f));
            Ok(s)
        }
        None => Ok(Scope { title: format!("function {}", m.fn_label(f)), cluster: None, members: BTreeSet::from([f]) }),
    }
}

/// The region `spec` dominates (`h2 graph islands`): the function and every
/// function reached only through it.
pub fn island_scope(m: &Model, spec: &str) -> Result<Scope> {
    let f = query::resolve(m, spec.trim())?;
    let members = super::islands::members(m, f)?;
    Ok(Scope { title: format!("island {}", m.fn_label(f)), cluster: None, members })
}

/// Instructions from `va`, at most `max`, in `h2 disasm`'s format; `note`
/// adds `  ; <text>` to the line it answers for.
pub fn disasm_lines(bytes: &[u8], va: u32, max: usize, note: &dyn Fn(&Instruction) -> Option<String>) -> Vec<String> {
    let mut dec = Decoder::with_ip(32, bytes, u64::from(va), DecoderOptions::NONE);
    let mut fmt = IntelFormatter::new();
    let mut text = String::new();
    let mut out = Vec::new();
    for insn in dec.iter().take(max) {
        text.clear();
        fmt.format(&insn, &mut text);
        let off = (insn.ip() as u32 - va) as usize;
        let hex: String = bytes[off..off + insn.len()].iter().map(|b| format!("{b:02x}")).collect();
        let mut line = format!("{:#010x}  {hex:<20} {text}", insn.ip());
        if let Some(n) = note(&insn) {
            let _ = write!(line, "  ; {n}");
        }
        out.push(line);
    }
    out
}

/// `NAME` or `NAME+0x10` for an address inside a named region.
fn region_ref(m: &Model, addr: u32) -> Option<String> {
    let r = m.region_at(addr)?;
    Some(if r.addr == addr { r.name.clone() } else { format!("{}+{:#x}", r.name, addr.wrapping_sub(r.addr)) })
}

/// What an instruction names: a function it calls or jumps to (marked
/// `inside` or with its side), a named global it addresses or loads.
fn insn_note(m: &Model, inside: &BTreeSet<u32>, own: u32, insn: &Instruction) -> Option<String> {
    let mut notes = Vec::new();
    for i in 0..insn.op_count() {
        match insn.op_kind(i) {
            OpKind::NearBranch32 => {
                let t = insn.near_branch_target() as u32;
                if t != own && m.funcs.contains_key(&t) {
                    let at = if inside.contains(&t) { "inside".to_owned() } else { format!("cut, {}", m.funcs[&t].side.name()) };
                    notes.push(format!("{} ({at})", m.fn_label(t)));
                }
            }
            OpKind::Memory if insn.memory_base() == Register::None => {
                if let Some(r) = region_ref(m, insn.memory_displacement32()) {
                    notes.push(r);
                }
            }
            OpKind::Immediate32 => {
                let v = insn.immediate32();
                if m.funcs.contains_key(&v) {
                    notes.push(format!("&{}", m.fn_label(v)));
                } else if let Some(r) = region_ref(m, v) {
                    notes.push(format!("&{r}"));
                }
            }
            _ => {}
        }
    }
    (!notes.is_empty()).then(|| notes.join("; "))
}

/// A point's signature: `(object: Stack(0), unit: Ecx) -> Eax, ret 8`.
fn sig_text(s: &Sig) -> String {
    match s {
        Sig::Opaque => "opaque".to_owned(),
        Sig::Site => "site".to_owned(),
        Sig::Fn { args, ret, pop } => {
            let a: Vec<String> = args.iter().map(|(n, l)| format!("{n}: {l:?}")).collect();
            let r = (*ret).map(|l| format!(" -> {l:?}")).unwrap_or_default();
            format!("({}){r}, ret {pop}", a.join(", "))
        }
    }
}

/// Where the far side of a crossing call runs.
fn far_side(m: &Model, a: u32) -> &'static str {
    match m.funcs.get(&a).map(|f| f.side) {
        Some(Side::Rust) => "already Rust",
        Some(Side::Lifted) => "lifted",
        Some(Side::Dropped) => "dropped",
        None => "not a function",
    }
}

fn cell(s: &str) -> String {
    if s.is_empty() { "-".to_owned() } else { s.replace('|', "\\|") }
}

#[derive(Default)]
struct Use {
    readers: BTreeSet<u32>,
    writers: BTreeSet<u32>,
    offsets: BTreeSet<i32>,
    outside_writers: BTreeSet<u32>,
}

/// The brief for `s`. `code` reads guest bytes for the disassembly (`None`
/// leaves it out); `max` bounds each function's listing.
pub fn brief(m: &Model, s: &Scope, code: Option<CodeBytes<'_>>, max: usize) -> Report {
    let inside = &s.members;
    let live = |a: u32| m.funcs.get(&a).is_some_and(|f| f.side != Side::Dropped);
    let mut text = format!("# Port brief: {}\n\n", s.title);
    let _ = writeln!(
        text,
        "{} functions. Port each as structured Rust; calls across the cut stay as the rewrite tool writes them; \
         tick parity proves the cluster before its lifted code goes (docs/apps/cli/translated-tier.md). \
         Write for headroom (docs/rewrites/sim-rewrite.md, section 1 \"Headroom\").\n",
        inside.len()
    );

    // Functions.
    let _ = writeln!(text, "## Functions\n");
    let _ = writeln!(text, "| addr | name | side | bytes | signature | evidence |\n|---|---|---|---:|---|---|");
    let mut fjs = Vec::new();
    for &a in inside {
        let f = &m.funcs[&a];
        let p = points::by_base(a);
        let sig = p.map(|p| sig_text(&p.sig)).unwrap_or_default();
        let doc = p.map(|p| p.doc).unwrap_or_default();
        let _ = writeln!(text, "| `{a:#010x}` | {} | {} | {} | {} | {} |", cell(&f.name), f.side.name(), f.bytes, cell(&sig), cell(doc));
        fjs.push(json!({"addr": a, "name": f.name, "side": f.side.name(), "bytes": f.bytes, "signature": sig, "doc": doc}));
    }

    // The cut.
    let mut out: BTreeMap<(u32, u32), BTreeSet<&str>> = BTreeMap::new();
    let mut inn: BTreeMap<(u32, u32), BTreeSet<&str>> = BTreeMap::new();
    // `declared` edges are a Rust crate's whole guest-call list and
    // `address_taken` ones every holder of a pointer: counted, not listed.
    let mut summarised: BTreeMap<(&str, bool), usize> = BTreeMap::new();
    for e in &m.edges {
        if e.from == e.to || !m.funcs.contains_key(&e.from) || !m.funcs.contains_key(&e.to) {
            continue;
        }
        if matches!(e.kind.as_str(), "declared" | "address_taken") {
            match (inside.contains(&e.from), inside.contains(&e.to)) {
                (true, false) => *summarised.entry((e.kind.as_str(), true)).or_default() += 1,
                (false, true) => *summarised.entry((e.kind.as_str(), false)).or_default() += 1,
                _ => {}
            }
            continue;
        }
        match (inside.contains(&e.from), inside.contains(&e.to)) {
            (true, false) if live(e.to) => {
                out.entry((e.from, e.to)).or_default().insert(&e.kind);
            }
            (false, true) if live(e.from) => {
                inn.entry((e.from, e.to)).or_default().insert(&e.kind);
            }
            _ => {}
        }
    }
    let _ = writeln!(text, "\n## The cut\n");
    let cut_table = |title: &str, rows: &BTreeMap<(u32, u32), BTreeSet<&str>>, far_is_to: bool, text: &mut String| -> Vec<Value> {
        let _ = writeln!(text, "### {title}\n");
        if rows.is_empty() {
            let _ = writeln!(text, "None.\n");
            return Vec::new();
        }
        let _ = writeln!(text, "| from | to | kinds | far side |\n|---|---|---|---|");
        let js = rows
            .iter()
            .map(|(&(from, to), kinds)| {
                let far = far_side(m, if far_is_to { to } else { from });
                let k: Vec<&str> = kinds.iter().copied().collect();
                let _ = writeln!(text, "| {} | {} | {} | {far} |", m.fn_label(from), m.fn_label(to), k.join(","));
                json!({"from": from, "to": to, "kinds": k, "far_side": far})
            })
            .collect();
        text.push('\n');
        js
    };
    if !summarised.is_empty() {
        let _ = writeln!(text, "Not listed: {}.\n", summarised.iter().map(|((k, out), n)| format!("{n} {k} edges {}", if *out { "out" } else { "in" })).collect::<Vec<_>>().join(", "));
    }
    let out_js = cut_table("Calls out (inside calls outside)", &out, true, &mut text);
    let in_js = cut_table("Calls in (outside calls inside)", &inn, false, &mut text);
    let ind: Vec<_> = m.indirect.iter().filter(|i| inside.contains(&i.from)).collect();
    let mut ind_js = Vec::new();
    if !ind.is_empty() {
        let _ = writeln!(text, "### Indirect calls inside\n\n| site | in | via | through |\n|---|---|---|---|");
        for i in &ind {
            let through = if i.global == 0 { "-".to_owned() } else { format!("{}+{:#x}", m.region_name(i.global), i.off) };
            let _ = writeln!(text, "| `{:#010x}` | `{:#x}` | {} | {through} |", i.site, i.from, i.via);
            ind_js.push(json!({"site": i.site, "caller": i.from, "via": i.via, "global": i.global, "off": i.off}));
        }
        text.push('\n');
    }

    // Globals.
    let mut uses: BTreeMap<(bool, u32), Use> = BTreeMap::new();
    for a in &m.accesses {
        if inside.contains(&a.func) {
            let u = uses.entry((a.ptr, a.base)).or_default();
            if a.read {
                u.readers.insert(a.func);
            }
            if a.write {
                u.writers.insert(a.func);
            }
            u.offsets.insert(a.off);
        }
    }
    for a in &m.accesses {
        if a.write && !inside.contains(&a.func) && live(a.func)
            && let Some(u) = uses.get_mut(&(a.ptr, a.base))
        {
            u.outside_writers.insert(a.func);
        }
    }
    let _ = writeln!(text, "## Globals touched\n");
    let mut gjs = Vec::new();
    if uses.is_empty() {
        let _ = writeln!(text, "None.\n");
    } else {
        let _ = writeln!(text, "| global | addr | kind | offsets | read by | written by | written outside |\n|---|---|---|---|---:|---:|---:|");
        for ((ptr, base), u) in &uses {
            let r = m.region_at(*base);
            let name = r.map_or_else(|| "unnamed".to_owned(), |r| r.name.clone());
            let shown = if *ptr { format!("[{name}]") } else { name.clone() };
            let kind = r.map_or("", |r| r.kind.as_str());
            let offs: Vec<String> = u.offsets.iter().map(|o| if *o < 0 { format!("-{:#x}", o.unsigned_abs()) } else { format!("+{o:#x}") }).collect();
            let _ = writeln!(
                text,
                "| {} | `{base:#010x}` | {} | {} | {} | {} | {} |",
                cell(&shown),
                cell(kind),
                offs.join(" "),
                u.readers.len(),
                u.writers.len(),
                u.outside_writers.len()
            );
            gjs.push(json!({"name": name, "addr": base, "pointer_target": ptr, "kind": kind, "offsets": u.offsets,
                "readers": u.readers, "writers": u.writers, "outside_writers": u.outside_writers}));
        }
        text.push('\n');
    }

    // Rust that already stands in for a member.
    let _ = writeln!(text, "## Existing Rust\n");
    let owners: Vec<_> = m.owners.iter().filter(|o| inside.contains(&o.addr)).collect();
    let bare: Vec<u32> =
        inside.iter().copied().filter(|a| m.funcs[a].side == Side::Rust && !owners.iter().any(|o| o.addr == *a)).collect();
    let mut pjs = Vec::new();
    if owners.is_empty() && bare.is_empty() {
        let _ = writeln!(text, "None.\n");
    } else {
        let _ = writeln!(text, "| addr | owner | point | feature | kind | source |\n|---|---|---|---|---|---|");
        for o in &owners {
            let _ = writeln!(text, "| `{:#010x}` | {} | {} | {} | {} | {} |", o.addr, o.side, cell(&o.point), cell(&o.feature), cell(&o.kind), cell(&o.source));
            pjs.push(json!({"addr": o.addr, "owner": o.side, "point": o.point, "feature": o.feature, "kind": o.kind, "source": o.source}));
        }
        for a in &bare {
            let _ = writeln!(text, "| `{a:#010x}` | rust | {} | - | - | - |", cell(&m.funcs[a].name));
            pjs.push(json!({"addr": a, "owner": "rust", "point": m.funcs[a].name}));
        }
        text.push('\n');
    }

    // Disassembly.
    let _ = writeln!(text, "## Disassembly\n");
    let mut djs = Vec::new();
    match code {
        None => {
            let _ = writeln!(text, "Left out: no image (`--image`, or the image the database was built from).\n");
        }
        Some(code) => {
            for &a in inside {
                let f = &m.funcs[&a];
                let len = if f.end > a { f.end - a } else { f.bytes };
                let head = if f.name.is_empty() { format!("{a:#010x}") } else { format!("{a:#010x} {}", f.name) };
                let _ = writeln!(text, "### {head}\n");
                if f.side == Side::Rust {
                    let _ = writeln!(text, "Already Rust: see Existing Rust.\n");
                    djs.push(json!({"addr": a, "lines": Value::Null, "rust": true}));
                    continue;
                }
                let Some(bytes) = code(a, len as usize) else {
                    let _ = writeln!(text, "No bytes in the image.\n");
                    djs.push(json!({"addr": a, "lines": Value::Null}));
                    continue;
                };
                let lines = disasm_lines(&bytes, a, max, &|i: &Instruction| insn_note(m, inside, a, i));
                let _ = writeln!(text, "```text\n{}\n```", lines.join("\n"));
                if lines.len() == max {
                    let _ = writeln!(text, "Cut at {max} instructions (`--limit`).");
                }
                text.push('\n');
                djs.push(json!({"addr": a, "lines": lines}));
            }
        }
    }

    Report {
        text,
        json: json!({"title": s.title, "cluster": s.cluster, "functions": fjs, "calls_out": out_js, "calls_in": in_js,
            "indirect_calls": ind_js, "globals": gjs, "rust": pjs, "disassembly": djs}),
    }
}
