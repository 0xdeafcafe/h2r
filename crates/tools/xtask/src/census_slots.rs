//! `cargo xtask census-slots`: every instruction in the retail image that
//! hard-codes the object pool's or the physics components' size, in a
//! function that touches one of their globals, or the Havok heap's page
//! limit anywhere
//! (docs/engine/sim-objects/notes/2026-12-15-slot-count-census.md).
//!
//! ```text
//! cargo xtask census-slots                          # TSV to stdout
//! cargo xtask census-slots --md census.md           # and a markdown table
//! cargo xtask census-slots --pruned /Volumes/Builds/h2recomp/image/src
//! cargo xtask census-slots --function 0x1cabc0      # every site in it too
//! cargo xtask census-slots --limit-sites            # the pools' limit sites
//! ```
//!
//! The functions are the ones `analyze::analyze` finds; each is walked
//! through its CFG (`analyze::cfg::CfgBuilder`) and decoded with iced-x86,
//! the decoder the recompiler uses. The real instructions are read, so the
//! lifter's flag masks (`0x800` is OF, `0x200` IF) never count.
//!
//! A function is in scope when one of its instructions names a watched
//! global ([`watched`]): a memory operand's displacement or a 32-bit
//! immediate. In scope, each instruction whose immediate is one of
//! [`IMMEDIATES`] is a row, with the way it is used ([`imm_uses`]). Any
//! instruction that names an address in the visit marks
//! (`0x4de2f8..0x4e0300`) is a row of its own, in scope or not, and so is
//! each use of the Havok heap's values ([`HEAP_IMMEDIATES`]), with the
//! class pool's offsets read as displacements too ([`HEAP_OFFSETS`]).
//!
//! The status column comes from the pruned table a lift writes
//! (`h2gen_pruned.c`, docs/recompiler/emit/lift-pruning.md, "Boot safety"):
//! `replaced (POINT)` for a root (an entry every boot profile replaces
//! with Rust marked `replaces_guest`), `dropped` for code inside a left-out
//! range, `lifted` otherwise. Without `--pruned` the column is `?`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use iced_x86::{Formatter, Instruction, IntelFormatter, Mnemonic, OpKind, Register};

const USAGE: &str = "\
cargo xtask census-slots [--xbe PATH] [--pruned PATH] [--md PATH] [--function ADDR]... [--limit-sites]

  --xbe PATH       the retail image (default $H2_XBE, then disc/default.xbe)
  --pruned PATH    the lift's h2gen_pruned.c (or its decoded text, or the
                   image's src directory holding it) for the status column
  --md PATH        also write the table as markdown
  --function ADDR  report every listed immediate in this function, global or
                   not (repeatable)
  --limit-sites    print the pools' limit sites and their status
                   (--md writes that table); exit 1 on an unreviewed one
";

/// The immediates that can be one of the two caps or derived from them:
/// 2048 objects (`0x800`, `0x7ff`, the marks clear `0x802`, the marks'
/// bytes `0x2000`), the 1 MiB object body heap (`0x100000`), 512
/// components (`0x200`, `0x1ff`), and the Havok heap's pages ([`HEAP_IMMEDIATES`]).
pub const IMMEDIATES: &[u32] = &[0x800, 0x7ff, 0x802, 0x2000, 0x100000, 0x200, 0x1ff, 0x76, 0x75, 0xf0340, 0xf03d0, 0x105470, 0x106470];

/// The Havok heap's page limit and what follows from it: `0x76` pages and
/// the last one, `0x75`; the page count at the class pool's `+0xf0340`
/// and its counters' end `0xf03d0`; the usable size `0x105470` and the
/// reservation `0x106470` (docs/engine/sim-havok/havok-step.md, "Page
/// limit"). Rows wherever they are, in scope or not: none of the heap's
/// functions has to name a global to use them.
pub const HEAP_IMMEDIATES: &[u32] = &[0x76, 0x75, 0xf0340, 0xf03d0, 0x105470, 0x106470];

/// The class pool's offsets, which its functions use as a displacement
/// (`mov ecx, [eax + 0xf0340]`): a row of use `disp`.
pub const HEAP_OFFSETS: &[u32] = &[0xf0340, 0xf03d0];

/// The component pool's 512: rows in a function that names the
/// components array `[0x51e9b8]`.
pub const COMPONENT_IMMEDIATES: &[u32] = &[0x200, 0x1ff];

/// First and one-past-last address of the visit marks: the in-use byte
/// `0x4de2f8`, the generation `0x4de2fc`, then 2,048 words.
pub const MARKS: (u32, u32) = (0x4de2f8, 0x4e0300);

/// The name of a watched global at `addr`, or `None`.
pub fn watched(addr: u32) -> Option<String> {
    let name = match addr {
        0x4e0300 => "objects",
        0x4de2ec => "object_bodies",
        0x51e9b8 => "components",
        0x479888 => "havok_heap",
        0x4de2d0 => "object_names",
        0x4de2d4..=0x4de2dc => return Some(format!("noncollideable_refs+{}", addr - 0x4de2d4)),
        0x4de2e0..=0x4de2e8 => return Some(format!("collideable_refs+{}", addr - 0x4de2e0)),
        _ => return marks(addr),
    };
    Some(name.to_owned())
}

/// The name of an address in the visit marks, or `None`.
pub fn marks(addr: u32) -> Option<String> {
    if !(MARKS.0..MARKS.1).contains(&addr) {
        return None;
    }
    Some(match addr {
        0x4de2f8 => "marks_lock".to_owned(),
        0x4de2fc => "marks_generation".to_owned(),
        0x4de300 => "marks".to_owned(),
        a => format!("marks+0x{:x}", a - 0x4de300),
    })
}

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub function: u32,
    pub site: u32,
    pub text: String,
    /// The watched globals the function names, comma-joined; for a marks
    /// row, the marks address itself.
    pub global: String,
    /// `None` for a marks row.
    pub imm: Option<u32>,
    /// `cmp`, `mask`, `mul`, `shl`, `sub`, `add`, `mov`, `push`, `disp` (a
    /// [`HEAP_OFFSETS`] displacement), or `marks`.
    pub kind: &'static str,
}

/// Every address an instruction names: memory displacements and 32-bit
/// immediates.
fn addresses(insn: &Instruction) -> Vec<u32> {
    let mut out = Vec::new();
    for i in 0..insn.op_count() {
        match insn.op_kind(i) {
            OpKind::Memory if !matches!(insn.memory_segment(), Register::FS | Register::GS) => {
                out.push(insn.memory_displacement32());
            }
            OpKind::Immediate32 => out.push(insn.immediate32()),
            _ => {}
        }
    }
    out
}

fn is_listed(v: u32) -> bool {
    IMMEDIATES.contains(&v)
}

/// The listed immediates an instruction uses, and how: `(value, use)`.
pub fn imm_uses(insn: &Instruction) -> Vec<(u32, &'static str)> {
    let mut out = Vec::new();
    for i in 0..insn.op_count() {
        let v = match insn.op_kind(i) {
            OpKind::Immediate8
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32 => insn.immediate(i) as u32,
            _ => continue,
        };
        let neg = v.wrapping_neg();
        let hit = match insn.mnemonic() {
            Mnemonic::Cmp => is_listed(v).then_some((v, "cmp")),
            Mnemonic::Test | Mnemonic::And => is_listed(v).then_some((v, "mask")),
            Mnemonic::Imul => is_listed(v).then_some((v, "mul")),
            Mnemonic::Sub | Mnemonic::Sbb => is_listed(v).then_some((v, "sub")),
            Mnemonic::Add | Mnemonic::Adc => {
                if is_listed(v) {
                    Some((v, "add"))
                } else if is_listed(neg) {
                    Some((neg, "sub"))
                } else {
                    None
                }
            }
            Mnemonic::Mov => is_listed(v).then_some((v, "mov")),
            Mnemonic::Push => is_listed(v).then_some((v, "push")),
            // A multiply by a power of two: `shl r, 11` is `* 0x800`.
            Mnemonic::Shl | Mnemonic::Sal => {
                if v < 32 && is_listed(1u32 << v) {
                    Some((1u32 << v, "shl"))
                } else {
                    None
                }
            }
            _ => None,
        };
        out.extend(hit);
    }
    // `lea r, [base + 0x800]` adds, `lea r, [base - 0x800]` subtracts.
    if insn.mnemonic() == Mnemonic::Lea && insn.memory_base() != Register::None {
        let d = insn.memory_displacement32();
        if is_listed(d) {
            out.push((d, "add"));
        } else if is_listed(d.wrapping_neg()) {
            out.push((d.wrapping_neg(), "sub"));
        }
    }
    // `mov ecx, [eax + 0xf0340]`: a class pool offset read or written.
    if insn.mnemonic() != Mnemonic::Lea
        && insn.memory_base() != Register::None
        && (0..insn.op_count()).any(|i| insn.op_kind(i) == OpKind::Memory)
        && HEAP_OFFSETS.contains(&insn.memory_displacement32())
    {
        out.push((insn.memory_displacement32(), "disp"));
    }
    out
}

/// Intel syntax with `0x` hex, as the docs write it.
pub fn text(insn: &Instruction) -> String {
    let mut f = IntelFormatter::new();
    let o = f.options_mut();
    o.set_hex_prefix("0x");
    o.set_hex_suffix("");
    o.set_uppercase_hex(false);
    o.set_add_leading_zero_to_hex_numbers(false);
    o.set_space_after_operand_separator(true);
    let mut s = String::new();
    f.format(insn, &mut s);
    s
}

/// The rows of one function, its instructions in address order. `forced`
/// puts it in scope with no watched global.
pub fn scan_function(function: u32, insns: &[Instruction], forced: bool) -> Vec<Site> {
    let mut touched = BTreeSet::new();
    let mut rows = Vec::new();
    for insn in insns {
        for a in addresses(insn) {
            if let Some(name) = watched(a) {
                touched.insert(name);
            }
            if let Some(name) = marks(a) {
                rows.push(Site {
                    function,
                    site: insn.ip32(),
                    text: text(insn),
                    global: name,
                    imm: None,
                    kind: "marks",
                });
            }
        }
    }
    // An instruction naming the same marks address twice is one row.
    rows.dedup();
    let in_scope = !touched.is_empty() || forced;
    let global = if touched.is_empty() { "-".to_owned() } else { touched.into_iter().collect::<Vec<_>>().join(",") };
    for insn in insns {
        for (imm, kind) in imm_uses(insn) {
            // The heap's values are rows out of scope too.
            if in_scope || HEAP_IMMEDIATES.contains(&imm) {
                rows.push(Site { function, site: insn.ip32(), text: text(insn), global: global.clone(), imm: Some(imm), kind });
            }
        }
    }
    rows.sort_by(|a, b| (a.site, a.imm, a.kind).cmp(&(b.site, b.imm, b.kind)));
    rows
}

/// The rows of every function the analysis finds.
pub fn census(xbe: &xbe::Xbe, analysis: &analyze::Analysis, forced: &BTreeSet<u32>) -> Vec<Site> {
    let builder = analyze::cfg::CfgBuilder::new(analysis, xbe);
    let mut rows = Vec::new();
    for &entry in analysis.functions.keys() {
        let Some(cfg) = builder.build(entry) else { continue };
        let mut pcs: Vec<u32> = cfg.blocks.values().flat_map(|b| b.insns.iter().copied()).collect();
        pcs.sort_unstable();
        pcs.dedup();
        let insns: Vec<Instruction> = pcs.iter().filter_map(|&pc| builder.code().decode(pc)).collect();
        rows.extend(scan_function(entry, &insns, forced.contains(&entry)));
    }
    rows
}

/// The pruned table: replaced roots and left-out ranges.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pruned {
    /// Entry to its hook point.
    pub roots: BTreeMap<u32, String>,
    /// `[start, end)`.
    pub ranges: Vec<(u32, u32)>,
}

impl Pruned {
    /// The table's text (`root`/`range` rows, docs/recompiler/emit/lift-pruning.md).
    pub fn parse(text: &str) -> Result<Pruned> {
        let hex = |s: &str| u32::from_str_radix(s, 16).with_context(|| format!("pruned table: bad address {s}"));
        let mut p = Pruned::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["root", entry, point, ..] => {
                    p.roots.insert(hex(entry)?, (*point).to_owned());
                }
                ["range", start, end, ..] => p.ranges.push((hex(start)?, hex(end)?)),
                _ => bail!("pruned table: not a root or range row: {line}"),
            }
        }
        Ok(p)
    }

    /// `replaced (POINT)`, `dropped` or `lifted`.
    pub fn status(&self, function: u32) -> String {
        if let Some(point) = self.roots.get(&function) {
            format!("replaced ({point})")
        } else if self.ranges.iter().any(|&(s, e)| (s..e).contains(&function)) {
            "dropped".to_owned()
        } else {
            "lifted".to_owned()
        }
    }
}

/// The table's text from `h2gen_pruned.c` (the `h2gen_pruned_v1` byte
/// array, up to its NUL) or from a file that is already text.
pub fn pruned_text(file: &str) -> Result<String> {
    if !file.contains("h2gen_pruned_v1") {
        return Ok(file.to_owned());
    }
    let body = file.split_once('{').map(|(_, b)| b).ok_or_else(|| anyhow!("h2gen_pruned.c: no array"))?;
    let body = body.split_once('}').map(|(b, _)| b).unwrap_or(body);
    let mut bytes = Vec::new();
    for tok in body.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let h = tok.strip_prefix("0x").ok_or_else(|| anyhow!("h2gen_pruned.c: bad byte {tok}"))?;
        let b = u8::from_str_radix(h, 16).with_context(|| format!("h2gen_pruned.c: bad byte {tok}"))?;
        if b == 0 {
            break;
        }
        bytes.push(b);
    }
    String::from_utf8(bytes).context("h2gen_pruned.c: not UTF-8")
}

fn read_pruned(path: &Path) -> Result<Pruned> {
    let file = if path.is_dir() {
        [path.join("h2gen_pruned.c"), path.join("src/h2gen_pruned.c")]
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| anyhow!("{}: no h2gen_pruned.c in it or in its src/", path.display()))?
    } else {
        path.to_owned()
    };
    let text = fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    Pruned::parse(&pruned_text(&text)?)
}

/// The TSV, header first.
pub fn tsv(rows: &[Site], status: &dyn Fn(u32) -> String) -> String {
    let mut s = String::from("function\tsite\tinsn\tglobal\timm\tuse\tstatus\n");
    for r in rows {
        let imm = r.imm.map_or("-".to_owned(), |v| format!("0x{v:x}"));
        let _ = writeln!(
            s,
            "0x{:x}\t0x{:x}\t{}\t{}\t{}\t{}\t{}",
            r.function,
            r.site,
            r.text,
            r.global,
            imm,
            r.kind,
            status(r.function)
        );
    }
    s
}

/// The markdown table.
pub fn markdown(rows: &[Site], status: &dyn Fn(u32) -> String) -> String {
    let mut s = String::from(
        "| Function | Site | Instruction | Global | Immediate | Use | Status |\n|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        let imm = r.imm.map_or("-".to_owned(), |v| format!("`0x{v:x}`"));
        let _ = writeln!(
            s,
            "| `0x{:x}` | `0x{:x}` | `{}` | {} | {} | {} | {} |",
            r.function,
            r.site,
            r.text.replace('|', "\\|"),
            r.global,
            imm,
            r.kind,
            status(r.function)
        );
    }
    s
}

/// The immediates that pin the object pool or its body heap: 2,048 slots
/// and what follows from them, and the 1 MiB heap. `--limit-sites` reports
/// these beside the object globals, and the physics limits
/// ([`HEAP_IMMEDIATES`], [`COMPONENT_IMMEDIATES`]) by [`limit_rows`].
pub const LIMIT_IMMEDIATES: &[u32] = &[0x800, 0x7ff, 0x802, 0x2000, 0x100000];

/// Functions `--limit-sites` scans with no watched global: the cluster
/// reference lists' `0x800` in `1cabc0`.
pub const LIMIT_FORCED: &[u32] = &[0x1cabc0];

/// What a site that pins a pool does under a raised limit: 4,096 objects,
/// more physics components, or a Havok heap of more pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Rust replaces the function, and it reads `sim_objects::limits` or,
    /// for the Havok heap, the limit its header names.
    Ported,
    /// A call-site hook supplies the limit; the lifted bytes stay. No site
    /// takes this route: each broken one is ported.
    #[allow(dead_code)]
    Hooked,
    /// The immediate is no count of the pool (a flag, a mask, a key, a
    /// character), or the function's Rust port takes its counts from the
    /// pool.
    Harmless,
    /// It breaks under a raised limit and nothing fixes it. No reviewed site is open;
    /// an unreviewed row reports `open` too.
    #[allow(dead_code)]
    Open,
}

impl Limit {
    pub fn name(self) -> &'static str {
        match self {
            Limit::Ported => "ported",
            Limit::Hooked => "hooked",
            Limit::Harmless => "harmless",
            Limit::Open => "open",
        }
    }
}

/// One reviewed stretch of the image: every limit row whose site is in
/// `from..to` has `status`, for the reason `why`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitSite {
    pub from: u32,
    pub to: u32,
    pub status: Limit,
    pub why: &'static str,
}

const fn one(site: u32, status: Limit, why: &'static str) -> LimitSite {
    LimitSite { from: site, to: site + 1, status, why }
}

const fn body(from: u32, last: u32, status: Limit, why: &'static str) -> LimitSite {
    LimitSite { from, to: last + 1, status, why }
}

/// Every limit row read by hand, in address order
/// (docs/engine/sim-objects/notes/2026-12-15-slot-count-census.md, "Limit
/// sites"). A single site is one instruction; a body covers a function's
/// instructions (from its entry to its last instruction), for the marks
/// readers. A row in none of them is `open`, unreviewed.
pub const LIMIT_SITES: &[LimitSite] = &[
    one(0x9d4f7, Limit::Harmless, "9d450: test edi, 0x800 on the update flags argument"),
    one(0x9d5dc, Limit::Harmless, "9d450: test edi, 0x2000 on the update flags argument"),
    one(0xa1fa0, Limit::Harmless, "a1f70: and eax, 0x7ff masks a flags argument"),
    one(0xa2163, Limit::Harmless, "a2140: and ebx, 0x7ff masks a flags argument"),
    one(0xa21a6, Limit::Harmless, "a2140: and eax, 0x800 tests a flag"),
    one(0xa3e59, Limit::Harmless, "a3df0: test edi, 0x800 tests a flag"),
    body(0xb67c0, 0xb68b9, Limit::Ported, "b67c0 objects_initialize: object_storage::initialize makes the array, the heap and the cluster tables at ObjectLimits and installs larger marks"),
    body(0xbb050, 0xbb427, Limit::Ported, "bb050 spatial visit: typed entry over sim_objects::marks"),
    body(0xbb430, 0xbb65e, Limit::Ported, "bb430 cluster objects: typed entry over sim_objects::marks"),
    one(0xbdf4b, Limit::Harmless, "bdef0: test edi, 0x800 is object type 11's bit"),
    body(0xbec70, 0xbec96, Limit::Ported, "bec70 object mark: typed entry over sim_objects::marks"),
    one(0xbf272, Limit::Ported, "bf240 collector root gather: collect_gather, at most ObjectLimits::slots"),
    one(0xbf3ee, Limit::Ported, "bf380 collector: collect reads ObjectLimits::slots"),
    one(0xcea5c, Limit::Harmless, "cea00: push 0x2000, a network update flag to b58c0"),
    one(0xea41e, Limit::Harmless, "ea1f0: push 0x800, a network update flag to b58c0"),
    one(0xea9f2, Limit::Harmless, "ea8e0: push 0x800, a network update flag to b58c0"),
    one(0xfff22, Limit::Harmless, "ffc60: push 0x2000, a network update flag to b58c0"),
    one(0x107323, Limit::Harmless, "1071e0: push 0x800, a network update flag to b58c0"),
    one(0x124a1d, Limit::Harmless, "124a1d: mov byte [edx], 0x75 is a value the function writes out, beside the flags word [0x4e61c0]"),
    one(0x1340f4, Limit::Harmless, "1340f4: lea eax, [ecx + esi + 0x75] is a field offset in a byte table"),
    body(0x13c5a0, 0x13c670, Limit::Ported, "13c5a0 marker children: typed entry over sim_objects::marks"),
    one(0x146b38, Limit::Ported, "146b30 heap reserve: push 0x106470; typed entry heap_entry reserves ClassPages::reservation"),
    one(0x146b66, Limit::Ported, "146b30 heap reserve: [base - 8] = 0x105470; typed entry heap_entry stores ClassPages::heap_bytes"),
    one(0x147009, Limit::Ported, "146fd0 pressure level: [P + 0xf0340] * 1/118 against 0.8; typed entry over havok_pressure::level, scaled to the header's limit"),
    one(0x147179, Limit::Ported, "147160 dispatcher free: class range end P + 0xf0340; typed entry, raised pages routed (sim_havok_heap::route)"),
    one(0x147259, Limit::Ported, "147240 dispatcher free: class range end P + 0xf0340; typed entry, raised pages routed (sim_havok_heap::route)"),
    one(0x147339, Limit::Ported, "147320 dispatcher free: class range end P + 0xf0340; typed entry, raised pages routed (sim_havok_heap::route)"),
    one(0x14855c, Limit::Harmless, "14855c: 0x75 is one entry of a stack table of values (0x2f, 0x34, 0x74, 0x75, 0x76, 0x7a, ...)"),
    one(0x148563, Limit::Harmless, "148563: 0x76 is one entry of a stack table of values (0x2f, 0x34, 0x74, 0x75, 0x76, 0x7a, ...)"),
    body(0x14b6a0, 0x14bab1, Limit::Ported, "14b6a0 players' BSP pass: mark_walks::players_bsp_switch over sim_objects::marks"),
    one(0x191cb2, Limit::Harmless, "19188c: 0x800 + object index is a HUD prompt key; a clash only skips a prompt's fade"),
    body(0x1a54a0, 0x1a56ae, Limit::Ported, "1a54a0 aim candidates: mark_walks::aim_candidates, a list of aim_object_capacity(marks) in a frame sized to it"),
    one(0x1c3964, Limit::Ported, "1c3930 room check: [[0x51e9a0]] < 0x200 marked objects; typed entry tag_ready compares with the components array's maximum"),
    body(0x1cabc0, 0x1cac5c, Limit::Harmless, "1cabc0 cluster tables: both are guest_layout::game_state::cluster::partition_new; the objects' two at ObjectLimits::slots (object_storage), the lights' at retail's 0x800, a count of its own and not the pool's; the lifted body no longer runs"),
    one(0x1cec5b, Limit::Ported, "1cec30 components initialize: mov ebx, 0x200; typed entry over physics_components::initialize at PhysicsLimits::components"),
    one(0x1d7137, Limit::Harmless, "1d70d0: mov esi, 0x802 is collision flags for 1d8d60"),
    one(0x215f8e, Limit::Harmless, "215f8e: sbb; and edx, 0x75 picks 0 or 0x75, a value pushed to a callee"),
    one(0x216c81, Limit::Harmless, "216c81: sbb; and eax, 0x75 picks 0 or 0x75 from a flag of [0x4e61c0]"),
    one(0x216cf7, Limit::Harmless, "216cf7: and eax, 0x75 picks 0 or 0x75 from a flag of [0x4e61c0]"),
    one(0x22c472, Limit::Harmless, "22c3e0 class construct: writes the page count [P + 0xf0340]; the counters stay at P + 0xf0340 under every limit"),
    one(0x22c8b2, Limit::Ported, "22c830 class allocate: reads the page count; typed entry over class_allocate_in"),
    one(0x22c8b8, Limit::Ported, "22c830 class allocate: cmp ebx, 0x76; typed entry over class_allocate_in at the header's limit"),
    one(0x22c8e3, Limit::Ported, "22c830 class allocate: writes the page count; typed entry over class_allocate_in"),
    one(0x22c96c, Limit::Ported, "22c830 class allocate: reads the page count; typed entry over class_allocate_in"),
    one(0x22c972, Limit::Ported, "22c830 class allocate: cmp eax, 0x76; typed entry over class_allocate_in at the header's limit"),
    one(0x22c98a, Limit::Ported, "22c830 class allocate: writes the page count; typed entry over class_allocate_in"),
    one(0x22cb00, Limit::Ported, "22cb00 class report: the pool's bytes 0xf03d0; typed entry class_report_entry at the header's limit"),
    one(0x22cb06, Limit::Ported, "22cb00 class report: 0x76 pages; typed entry class_report_entry at the header's limit"),
    one(0x22cb0d, Limit::Ported, "22cb00 class report: reads the page count; typed entry class_report_entry"),
    one(0x23697c, Limit::Harmless, "23697c: push 0x75, an argument to 0x2238f4 beside 0x216c40's value"),
    one(0x236995, Limit::Harmless, "236995: push 0x75, an argument to 0x2238f4"),
    one(0x2369a6, Limit::Harmless, "2369a6: push 0x75, an argument to 0x2238f4"),
    one(0x2394e0, Limit::Harmless, "2394e0: push 0x75 with a string and 3, 4 to the log call 0x19b5af"),
    body(0x263210, 0x26366d, Limit::Ported, "263210 targeting refresh: sim-ai over sim_objects::marks"),
    body(0x269250, 0x2694c1, Limit::Ported, "269250 clump upkeep: sim-ai over sim_objects::marks"),
    body(0x269580, 0x269860, Limit::Ported, "269580 clump upkeep: sim-ai over sim_objects::marks"),
    body(0x269870, 0x269d9f, Limit::Ported, "269870 clump upkeep: sim-ai over sim_objects::marks"),
    body(0x269e60, 0x26a1e5, Limit::Ported, "269e60 clump membership: sim-ai over sim_objects::marks"),
    body(0x26a740, 0x26a77d, Limit::Ported, "26a740 clump membership: sim-ai over sim_objects::marks"),
    one(0x2b561d, Limit::Harmless, "2b561d: lea eax, [ebp + 0x76], a local's address pushed to 0x1a33c4"),
    one(0x2b625a, Limit::Harmless, "2b625a: lea eax, [ebp + 0x76], a local's address pushed as an argument"),
    one(0x2d11c5, Limit::Harmless, "2d11c5: cmp cl, 0x75 is the character 'u' in a parser"),
    one(0x32332e, Limit::Harmless, "32332e: cmp al, 0x75 is the printf conversion 'u'"),
    one(0x323c19, Limit::Harmless, "323c19: cmp ax, 0x75 is the wide printf conversion 'u'"),
];

/// The reviewed stretch holding `site`, if any.
pub fn limit_site(site: u32) -> Option<&'static LimitSite> {
    LIMIT_SITES.iter().find(|s| (s.from..s.to).contains(&site))
}

/// Whether a watched global's name is one of the object pool's.
fn object_global(name: &str) -> bool {
    ["objects", "object_bodies", "object_names", "noncollideable_refs", "collideable_refs", "marks"]
        .iter()
        .any(|g| name.starts_with(g))
}

/// The census rows that pin a pool: every marks row; each
/// [`LIMIT_IMMEDIATES`] row in a function that names an object global or
/// is in [`LIMIT_FORCED`]; every [`HEAP_IMMEDIATES`] row, wherever it is;
/// and each [`COMPONENT_IMMEDIATES`] row in a function that names the
/// components array.
pub fn limit_rows(rows: &[Site]) -> Vec<&Site> {
    rows.iter()
        .filter(|r| match r.imm {
            None => r.kind == "marks",
            Some(v) => {
                let objects = LIMIT_IMMEDIATES.contains(&v)
                    && (r.global.split(',').any(object_global) || (r.global == "-" && LIMIT_FORCED.contains(&r.function)));
                let components = COMPONENT_IMMEDIATES.contains(&v) && r.global.split(',').any(|g| g == "components");
                objects || components || HEAP_IMMEDIATES.contains(&v)
            }
        })
        .collect()
}

/// A row's status and reason: its reviewed stretch, or `open`, unreviewed.
pub fn limit_status(r: &Site) -> (&'static str, &'static str) {
    limit_site(r.site).map_or(("open", "unreviewed: read it, then add it to LIMIT_SITES"), |s| (s.status.name(), s.why))
}

/// The `--limit-sites` report as TSV, header first.
pub fn limit_tsv(rows: &[&Site]) -> String {
    let mut s = String::from("function\tsite\tinsn\timm\tstatus\twhy\n");
    for r in rows {
        let imm = r.imm.map_or("marks".to_owned(), |v| format!("0x{v:x}"));
        let (status, why) = limit_status(r);
        let _ = writeln!(s, "0x{:x}\t0x{:x}\t{}\t{}\t{}\t{}", r.function, r.site, r.text, imm, status, why);
    }
    s
}

/// The `--limit-sites` report as markdown.
pub fn limit_markdown(rows: &[&Site]) -> String {
    let mut s = String::from("| Function | Site | Instruction | Immediate | Status | Why |\n|---|---|---|---|---|---|\n");
    for r in rows {
        let imm = r.imm.map_or("marks".to_owned(), |v| format!("`0x{v:x}`"));
        let (status, why) = limit_status(r);
        let _ = writeln!(
            s,
            "| `0x{:x}` | `0x{:x}` | `{}` | {} | {} | {} |",
            r.function,
            r.site,
            r.text.replace('|', "\\|"),
            imm,
            status,
            why
        );
    }
    s
}

/// The reviewed stretches no row falls in: a site the census no longer
/// finds.
pub fn stale_limit_sites(rows: &[&Site]) -> Vec<&'static LimitSite> {
    LIMIT_SITES.iter().filter(|s| !rows.iter().any(|r| (s.from..s.to).contains(&r.site))).collect()
}

#[derive(Debug, Default, PartialEq)]
struct Opts {
    xbe: Option<PathBuf>,
    pruned: Option<PathBuf>,
    md: Option<PathBuf>,
    functions: BTreeSet<u32>,
    limit_sites: bool,
    help: bool,
}

fn parse_addr(s: &str) -> std::result::Result<u32, String> {
    let h = s.strip_prefix("0x").unwrap_or(s);
    u32::from_str_radix(h, 16).map_err(|_| format!("not a hex address: {s}"))
}

fn parse(args: &[String]) -> std::result::Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| {
            inline.clone().or_else(|| it.next().cloned()).ok_or_else(|| format!("argument {name}: expected one argument"))
        };
        match flag {
            "--xbe" => o.xbe = Some(value("--xbe")?.into()),
            "--pruned" => o.pruned = Some(value("--pruned")?.into()),
            "--md" => o.md = Some(value("--md")?.into()),
            "--function" => {
                o.functions.insert(parse_addr(&value("--function")?)?);
            }
            "--limit-sites" => o.limit_sites = true,
            "-h" | "--help" => o.help = true,
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    Ok(o)
}

/// `--xbe`, else `$H2_XBE`, else `disc/default.xbe` in the checkout.
fn xbe_path(root: &Path, given: Option<&Path>) -> Result<PathBuf> {
    let p = match (given, std::env::var_os("H2_XBE")) {
        (Some(p), _) => p.to_owned(),
        (None, Some(p)) => PathBuf::from(p),
        (None, None) => root.join("disc/default.xbe"),
    };
    if !p.is_file() {
        bail!("{}: no retail image (give --xbe or set H2_XBE)", p.display());
    }
    Ok(p)
}

/// Read and analyse the image, then scan it.
pub fn census_of(path: &Path, forced: &BTreeSet<u32>) -> Result<Vec<Site>> {
    let data = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let x = xbe::Xbe::parse(&data).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let analysis = analyze::analyze(&x).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    Ok(census(&x, &analysis, forced))
}

/// `--limit-sites`: the report, `1` when a row is unreviewed.
fn limit_sites(path: &Path, md: Option<&Path>) -> Result<i32> {
    let forced: BTreeSet<u32> = LIMIT_FORCED.iter().copied().collect();
    let all = census_of(path, &forced)?;
    let rows = limit_rows(&all);
    print!("{}", limit_tsv(&rows));
    if let Some(md) = md {
        fs::write(md, limit_markdown(&rows)).with_context(|| format!("writing {}", md.display()))?;
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut unreviewed = 0;
    for r in &rows {
        *counts.entry(limit_status(r).0).or_default() += 1;
        unreviewed += usize::from(limit_site(r.site).is_none());
    }
    let counts: Vec<String> = counts.iter().map(|(k, n)| format!("{n} {k}")).collect();
    eprintln!("census-slots: {} limit sites: {}; {} unreviewed", rows.len(), counts.join(", "), unreviewed);
    for s in stale_limit_sites(&rows) {
        eprintln!("census-slots: no row at 0x{:x}..0x{:x} any more ({})", s.from, s.to, s.why);
    }
    Ok(i32::from(unreviewed != 0))
}

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let o = match parse(args) {
        Ok(o) => o,
        Err(msg) => {
            eprint!("{USAGE}");
            eprintln!("census-slots: error: {msg}");
            return Ok(2);
        }
    };
    if o.help {
        print!("{USAGE}");
        return Ok(0);
    }
    let path = xbe_path(root, o.xbe.as_deref())?;
    if o.limit_sites {
        return limit_sites(&path, o.md.as_deref());
    }
    let pruned = o.pruned.as_deref().map(read_pruned).transpose()?;
    let rows = census_of(&path, &o.functions)?;
    let status = |f: u32| pruned.as_ref().map_or("?".to_owned(), |p| p.status(f));
    print!("{}", tsv(&rows, &status));
    if let Some(md) = &o.md {
        fs::write(md, markdown(&rows, &status)).with_context(|| format!("writing {}", md.display()))?;
    }
    let functions: BTreeSet<u32> = rows.iter().map(|r| r.function).collect();
    let marks = rows.iter().filter(|r| r.kind == "marks").count();
    eprintln!(
        "census-slots: {} rows in {} functions ({} marks rows){}",
        rows.len(),
        functions.len(),
        marks,
        if pruned.is_none() { "; no --pruned, status is ?" } else { "" }
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::{Decoder, DecoderOptions};

    fn decode(ip: u32, bytes: &[u8]) -> Vec<Instruction> {
        let mut d = Decoder::with_ip(32, bytes, u64::from(ip), DecoderOptions::NONE);
        let mut v = Vec::new();
        while d.can_decode() {
            v.push(d.decode());
        }
        v
    }

    #[test]
    fn a_count_beside_the_objects_global_is_a_row() {
        // objects_initialize 0xb67e1: mov eax, 0x800; mov [0x4e0300], eax
        let insns = decode(0xb67e1, &[0xb8, 0x00, 0x08, 0x00, 0x00, 0xa3, 0x00, 0x03, 0x4e, 0x00]);
        let rows = scan_function(0xb67c0, &insns, false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        let r = &rows[0];
        assert_eq!((r.site, r.imm, r.kind, r.global.as_str()), (0xb67e1, Some(0x800), "mov", "objects"));
        assert_eq!(r.text, "mov eax, 0x800");
    }

    #[test]
    fn a_marks_access_is_a_row_with_or_without_a_count() {
        // bb430 0xbb4ef: cmp [4*edx + 0x4de300], edi
        let insns = decode(0xbb4ef, &[0x39, 0x3c, 0x95, 0x00, 0xe3, 0x4d, 0x00]);
        let rows = scan_function(0xbb430, &insns, false);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!((rows[0].kind, rows[0].imm, rows[0].global.as_str()), ("marks", None, "marks"));
        // inc dword ptr [0x4de2fc]: the generation
        let rows = scan_function(0xbb430, &decode(0xbb449, &[0xff, 0x05, 0xfc, 0xe2, 0x4d, 0x00]), false);
        assert_eq!(rows[0].global, "marks_generation");
    }

    #[test]
    fn a_count_with_no_watched_global_is_left_out_unless_forced() {
        // cmp eax, 0x800
        let insns = decode(0x9e37d, &[0x3d, 0x00, 0x08, 0x00, 0x00]);
        assert!(scan_function(0x9dfc0, &insns, false).is_empty());
        let rows = scan_function(0x9dfc0, &insns, true);
        assert_eq!((rows[0].kind, rows[0].imm, rows[0].global.as_str()), ("cmp", Some(0x800), "-"));
    }

    #[test]
    fn a_negative_add_is_a_subtract_and_a_shift_a_multiply() {
        // mov ecx, [0x51e9b8]; add eax, -0x200; shl edx, 9; and eax, 0x1ff; cmp ax, 0x280
        let bytes = [
            0x8b, 0x0d, 0xb8, 0xe9, 0x51, 0x00, // mov ecx, [0x51e9b8]
            0x05, 0x00, 0xfe, 0xff, 0xff, // add eax, 0xfffffe00
            0xc1, 0xe2, 0x09, // shl edx, 9
            0x25, 0xff, 0x01, 0x00, 0x00, // and eax, 0x1ff
            0x66, 0x3d, 0x80, 0x02, // cmp ax, 0x280
        ];
        let rows = scan_function(0x100000, &decode(0x100000, &bytes), false);
        let got: Vec<(u32, &str)> = rows.iter().map(|r| (r.imm.unwrap(), r.kind)).collect();
        assert_eq!(got, vec![(0x200, "sub"), (0x200, "shl"), (0x1ff, "mask")]);
        assert!(rows.iter().all(|r| r.global == "components"));
    }

    #[test]
    fn the_heaps_values_are_rows_out_of_scope_and_its_offsets_as_displacements() {
        let bytes = [
            0x8b, 0x88, 0x40, 0x03, 0x0f, 0x00, // mov ecx, [eax + 0xf0340]
            0x83, 0xfb, 0x76, // cmp ebx, 0x76
            0x3c, 0x75, // cmp al, 0x75
            0x8d, 0x81, 0x40, 0x03, 0x0f, 0x00, // lea eax, [ecx + 0xf0340]
            0x3d, 0x00, 0x08, 0x00, 0x00, // cmp eax, 0x800: out of scope, no row
        ];
        let rows = scan_function(0x22c830, &decode(0x22c830, &bytes), false);
        let got: Vec<(u32, &str)> = rows.iter().map(|r| (r.imm.unwrap(), r.kind)).collect();
        assert_eq!(got, vec![(0xf0340, "disp"), (0x76, "cmp"), (0x75, "cmp"), (0xf0340, "add")]);
        assert!(rows.iter().all(|r| r.global == "-"));
    }

    #[test]
    fn the_pruned_table_names_replaced_dropped_and_lifted() {
        let text = "root\t000bb050\tOBJECT_CALLOUTS\tsim\n\
                    range\t000bb050\t000bb200\t000bb050\n\
                    range\t00100000\t00100100\t00000000\n";
        let p = Pruned::parse(text).unwrap();
        assert_eq!(p.status(0xbb050), "replaced (OBJECT_CALLOUTS)");
        assert_eq!(p.status(0x100010), "dropped");
        assert_eq!(p.status(0xb67c0), "lifted");
        // The clang tier's C file: the same text as bytes, NUL-terminated.
        let c = "H2_EXPORT const unsigned char h2gen_pruned_v1[] = {\n    0x72, 0x6f, 0x6f, 0x74, 0x09, 0x30, 0x30, 0x30,\n    0x30, 0x30, 0x30, 0x31, 0x30, 0x09, 0x50, 0x09, 0x66, 0x0a, 0x00,\n};\n";
        let p = Pruned::parse(&pruned_text(c).unwrap()).unwrap();
        assert_eq!(p.status(0x10), "replaced (P)");
    }

    #[test]
    fn options_parse() {
        let args: Vec<String> = ["--md", "a.md", "--function=0x1cabc0", "--function", "b67c0"].map(String::from).to_vec();
        let o = parse(&args).unwrap();
        assert_eq!(o.md, Some(PathBuf::from("a.md")));
        assert_eq!(o.functions, [0x1cabc0, 0xb67c0].into_iter().collect());
        assert!(!o.limit_sites);
        assert!(parse(&["--limit-sites".to_owned()]).unwrap().limit_sites);
        assert!(parse(&["--nope".to_owned()]).is_err());
    }

    /// `$H2_XBE`, or `disc/default.xbe` in the checkout; skips without one.
    /// Checks rows read by hand (the census note), then the whole table
    /// against `testdata/census-slots.tsv` when it exists;
    /// `H2_UPDATE_SNAPSHOTS=1` writes it. The status column is left out:
    /// it depends on the lift, not the image.
    #[test]
    fn the_census_of_the_retail_image() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let Ok(path) = xbe_path(&root, None) else {
            eprintln!("census-slots: no retail image ($H2_XBE or disc/default.xbe); skipping");
            return;
        };
        let forced: BTreeSet<u32> = [0x1cabc0].into_iter().collect();
        let rows = census_of(&path, &forced).unwrap();
        let has = |f: u32, site: u32, imm: Option<u32>, kind: &str| {
            rows.iter().any(|r| r.function == f && r.site == site && r.imm == imm && r.kind == kind)
        };
        // objects_initialize: the slot count and the marks clear.
        assert!(has(0xb67c0, 0xb67e1, Some(0x800), "mov"), "0xb67e1");
        assert!(has(0xb67c0, 0xb684f, Some(0x802), "mov"), "0xb684f");
        assert!(has(0xb67c0, 0xb67f5, Some(0x100000), "mov"), "0xb67f5");
        assert!(has(0xb67c0, 0xb6854, None, "marks"), "0xb6854");
        // The components array: 0x200 of 0xa0.
        assert!(has(0x1cec30, 0x1cec5b, Some(0x200), "mov"), "0x1cec5b");
        // The Havok heap's size.
        assert!(has(0x146b30, 0x146b38, Some(0x106470), "push"), "0x146b38");
        // A marks reader.
        assert!(has(0xbb430, 0xbb4ef, None, "marks"), "0xbb4ef");
        // The cluster reference lists' 0x800 (forced: no watched global).
        assert!(has(0x1cabc0, 0x1cabdb, Some(0x800), "mov"), "0x1cabdb");
        // The collector's free-slot test: 0x800 - [objects + 0x3c] <= 0x66.
        assert!(has(0xbf380, 0xbf3ee, Some(0x800), "mov"), "0xbf3ee");
        // The collector gate reads the header, never 0x800.
        assert!(!rows.iter().any(|r| r.function == 0xbf1c0 && r.imm.is_some()), "bf1c0");

        let table = tsv(&rows, &|_: u32| String::new());
        let table: String = table.lines().map(|l| l.trim_end_matches('\t').to_owned() + "\n").collect();
        let snap = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/census-slots.tsv");
        if std::env::var_os("H2_UPDATE_SNAPSHOTS").is_some() {
            fs::create_dir_all(snap.parent().unwrap()).unwrap();
            fs::write(&snap, &table).unwrap();
            return;
        }
        match fs::read_to_string(&snap) {
            Ok(want) => assert_eq!(want, table, "the census changed; H2_UPDATE_SNAPSHOTS=1 rewrites {}", snap.display()),
            Err(_) => eprintln!("census-slots: no {}; H2_UPDATE_SNAPSHOTS=1 writes it", snap.display()),
        }
    }

    fn row(function: u32, site: u32, global: &str, imm: Option<u32>, kind: &'static str) -> Site {
        Site { function, site, text: format!("insn {site:x}"), global: global.to_owned(), imm, kind }
    }

    #[test]
    fn the_limit_sites_are_in_order_and_apart() {
        for s in LIMIT_SITES {
            assert!(s.from < s.to, "{s:?}");
        }
        for w in LIMIT_SITES.windows(2) {
            assert!(w[0].to <= w[1].from, "{:?} overlaps {:?}", w[0], w[1]);
        }
        assert_eq!(limit_site(0xbf272).map(|s| s.status), Some(Limit::Ported));
        assert_eq!(limit_site(0xb6854).map(|s| s.status), Some(Limit::Ported), "b67c0's marks clear");
        assert_eq!(limit_site(0x1a5595).map(|s| s.status), Some(Limit::Ported), "1a54a0's push 0x800");
        assert_eq!(limit_site(0x1cabdb).map(|s| s.status), Some(Limit::Harmless), "1cabc0's lists are the lights' retail count or the objects' slots, in Rust");
        assert!(LIMIT_SITES.iter().all(|s| s.status != Limit::Open), "no reviewed site is open");
        assert_eq!(limit_site(0xbb4ef).map(|s| s.status), Some(Limit::Ported), "a bb430 marks read");
        assert_eq!(limit_site(0xbf273), None);
        // The physics limits.
        assert_eq!(limit_site(0x22c8b8).map(|s| s.status), Some(Limit::Ported), "22c830's cmp 0x76");
        assert_eq!(limit_site(0x22cb06).map(|s| s.status), Some(Limit::Ported), "22cb00's 0x76");
        assert_eq!(limit_site(0x1c3964).map(|s| s.status), Some(Limit::Ported), "1c3930's cmp 0x200");
        assert_eq!(limit_site(0x32332e).map(|s| s.status), Some(Limit::Harmless), "printf's 'u'");
    }

    #[test]
    fn the_limit_rows_are_the_pools() {
        let rows = vec![
            row(0xbf240, 0xbf272, "objects", Some(0x800), "cmp"),
            row(0xb67c0, 0xb67f5, "objects,object_bodies", Some(0x100000), "mov"),
            row(0xbb430, 0xbb4ef, "marks", None, "marks"),
            row(0x9d450, 0x9d5dc, "collideable_refs+4", Some(0x2000), "mask"),
            row(0x1cabc0, 0x1cabdb, "-", Some(0x800), "mov"),
            // The physics lane's: a component count (a row), and 0x800
            // beside the components alone (none).
            row(0x1cec30, 0x1cec5b, "components", Some(0x200), "mov"),
            row(0x1cf000, 0x1cf010, "components,havok_heap", Some(0x800), "cmp"),
            // Forced, but not for the pool.
            row(0x9dfc0, 0x9e37d, "-", Some(0x800), "cmp"),
            // An object function's physics immediate.
            row(0xb67c0, 0xb6900, "objects", Some(0x1ff), "mask"),
            // The heap's values wherever they are.
            row(0x22c830, 0x22c8b8, "-", Some(0x76), "cmp"),
            row(0x323183, 0x32332e, "-", Some(0x75), "cmp"),
            row(0x22c830, 0x22c8b2, "-", Some(0xf0340), "disp"),
            // 0x200 beside something other than the components.
            row(0x9d450, 0x9d600, "objects", Some(0x200), "cmp"),
        ];
        let got: Vec<u32> = limit_rows(&rows).iter().map(|r| r.site).collect();
        assert_eq!(got, [0xbf272, 0xb67f5, 0xbb4ef, 0x9d5dc, 0x1cabdb, 0x1cec5b, 0x22c8b8, 0x32332e, 0x22c8b2]);
    }

    #[test]
    fn the_limit_report_names_each_status_and_the_unreviewed() {
        let rows = [
            row(0xbf240, 0xbf272, "objects", Some(0x800), "cmp"),
            row(0x9d450, 0x9d4f7, "objects", Some(0x800), "mask"),
            row(0x1a54a0, 0x1a5595, "objects", Some(0x800), "push"),
            row(0xbb430, 0xbb4ef, "marks", None, "marks"),
            row(0x123450, 0x123456, "objects", Some(0x7ff), "cmp"),
        ];
        let rows: Vec<&Site> = rows.iter().collect();
        let want = "function\tsite\tinsn\timm\tstatus\twhy\n\
            0xbf240\t0xbf272\tinsn bf272\t0x800\tported\tbf240 collector root gather: collect_gather, at most ObjectLimits::slots\n\
            0x9d450\t0x9d4f7\tinsn 9d4f7\t0x800\tharmless\t9d450: test edi, 0x800 on the update flags argument\n\
            0x1a54a0\t0x1a5595\tinsn 1a5595\t0x800\tported\t1a54a0 aim candidates: mark_walks::aim_candidates, a list of aim_object_capacity(marks) in a frame sized to it\n\
            0xbb430\t0xbb4ef\tinsn bb4ef\tmarks\tported\tbb430 cluster objects: typed entry over sim_objects::marks\n\
            0x123450\t0x123456\tinsn 123456\t0x7ff\topen\tunreviewed: read it, then add it to LIMIT_SITES\n";
        assert_eq!(limit_tsv(&rows), want);
        assert!(limit_markdown(&rows).contains("| `0xbf240` | `0xbf272` | `insn bf272` | `0x800` | ported |"));
        let stale = stale_limit_sites(&rows);
        assert!(stale.iter().any(|s| s.from == 0xa1fa0), "a site no row reaches is stale");
        assert!(!stale.iter().any(|s| s.from == 0xbf272 || s.from == 0xbb430));
    }

    /// `--limit-sites` over the retail image ($H2_XBE or disc/default.xbe;
    /// skips without one): no row is unreviewed, then the report against
    /// `testdata/census-limit-sites.tsv` when it exists;
    /// `H2_UPDATE_SNAPSHOTS=1` writes it.
    #[test]
    fn the_limit_sites_of_the_retail_image() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let Ok(path) = xbe_path(&root, None) else {
            eprintln!("census-slots: no retail image ($H2_XBE or disc/default.xbe); skipping");
            return;
        };
        let forced: BTreeSet<u32> = LIMIT_FORCED.iter().copied().collect();
        let all = census_of(&path, &forced).unwrap();
        let rows = limit_rows(&all);
        let unreviewed: Vec<String> = rows
            .iter()
            .filter(|r| limit_site(r.site).is_none())
            .map(|r| format!("0x{:x} 0x{:x} {}", r.function, r.site, r.text))
            .collect();
        assert!(unreviewed.is_empty(), "limit sites nobody read: {unreviewed:#?}");
        for s in stale_limit_sites(&rows) {
            eprintln!("census-slots: no row at 0x{:x}..0x{:x} ({})", s.from, s.to, s.why);
        }
        let table = limit_tsv(&rows);
        let snap = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/census-limit-sites.tsv");
        if std::env::var_os("H2_UPDATE_SNAPSHOTS").is_some() {
            fs::create_dir_all(snap.parent().unwrap()).unwrap();
            fs::write(&snap, &table).unwrap();
            return;
        }
        match fs::read_to_string(&snap) {
            Ok(want) => assert_eq!(want, table, "the limit sites changed; H2_UPDATE_SNAPSHOTS=1 rewrites {}", snap.display()),
            Err(_) => eprintln!("census-slots: no {}; H2_UPDATE_SNAPSHOTS=1 writes it", snap.display()),
        }
    }
}
