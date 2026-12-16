//! `cargo xtask probe sim-liveness`: register liveness at the object-update
//! entries and their call sites.
//!
//! ```text
//! cargo xtask probe sim-liveness                    # the built-in list, markdown
//! cargo xtask probe sim-liveness --text             # plain text, with call details
//! cargo xtask probe sim-liveness 0xbc470 0xbdef0    # only these entries
//! cargo xtask probe sim-liveness --h2 ~/.cargo/bin/h2 --repo ~/src/h2recomp
//! ```
//!
//! It shells out to `h2 disasm <addr> <count>` (run with the main checkout as
//! the working directory, where disc/default.xbe lives), parses the Intel
//! syntax it prints and walks the control flow. Nothing from the image is
//! written anywhere: the output is register and flag names per address.
//!
//! Two questions, both "read before written along some path":
//!
//! - entry: for a function entry, which integer registers and which
//!   arithmetic flags the function reads before it writes them. That is what
//!   the function takes from its caller.
//! - site: for a call's return address, which registers and flags the caller
//!   reads after the return before writing them. That is what the caller
//!   takes from the callee.
//!
//! Rules of the walk (docs/engine/sim-objects/object-update.md, "Register
//! liveness"):
//!
//! - Every conditional branch is followed both ways. A path stops at `ret`,
//!   at `int3`, at an indirect `jmp`, at a `jmp` out of the function (a target
//!   below the entry, a known entry, or one past `int3` padding), when every
//!   register and flag is written, or after --max-path instructions. A
//!   visited set keyed by (address, written-state) bounds the work.
//! - Sub-registers map to their parent with byte precision: writing `al`
//!   defines only the low byte of `eax`, so a later read of `eax` is still a
//!   read of the caller's upper bytes.
//! - `xor r,r`, `sub r,r` and `sbb r,r` (the last reads CF) count as writes
//!   of r without a read of r.
//! - A `call` is not entered. The walk records "reaches call X with these
//!   registers unwritten" (what X could take as arguments, beyond what the
//!   walk proves), then continues after it as if X wrote no register. That
//!   over-reports live registers after a call, never under-reports. Flags
//!   are taken as written by every call (no MSVC code reads flags across a
//!   call; a callee that preserves them would make this wrong).
//! - `esp` is always live and is left out of the output.
//!
//! Limitations: indirect jumps (jump tables) end the path and are counted;
//! data inside a function that the linear decoder misreads is not detected;
//! x87 and SSE registers are not tracked (only integer registers and
//! EFLAGS); a shift by a zero count is taken as writing the flags.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const REGS: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];
const ESP: usize = 4;
/// A register (index into `REGS`) and a byte mask: bit 0 the low byte, bit 1
/// the second byte, bit 2 the upper half.
type Reg = (usize, u8);

// Flag bits, in the order they print.
const CF: u8 = 1;
const PF: u8 = 2;
const AF: u8 = 4;
const ZF: u8 = 8;
const SF: u8 = 16;
const OF: u8 = 32;
const DF: u8 = 64;
const FLAG_NAMES: [(u8, &str); 7] = [(CF, "CF"), (PF, "PF"), (AF, "AF"), (ZF, "ZF"), (SF, "SF"), (OF, "OF"), (DF, "DF")];
const ARITH: u8 = CF | PF | AF | ZF | SF | OF;
const ALL_FLAGS: u8 = ARITH | DF;

fn sub(name: &str) -> Option<Reg> {
    for (i, r) in REGS.iter().enumerate() {
        if name == *r {
            return Some((i, 7));
        }
        if name == &r[1..] {
            return Some((i, 3));
        }
    }
    match name {
        "al" => Some((0, 1)),
        "ah" => Some((0, 2)),
        "cl" => Some((1, 1)),
        "ch" => Some((1, 2)),
        "dl" => Some((2, 1)),
        "dh" => Some((2, 2)),
        "bl" => Some((3, 1)),
        "bh" => Some((3, 2)),
        _ => None,
    }
}

fn cc_reads(cc: &str) -> Option<u8> {
    Some(match cc {
        "o" | "no" => OF,
        "b" | "c" | "nae" | "ae" | "nb" | "nc" => CF,
        "e" | "z" | "ne" | "nz" => ZF,
        "be" | "na" | "a" | "nbe" => CF | ZF,
        "s" | "ns" => SF,
        "p" | "pe" | "np" | "po" => PF,
        "l" | "nge" | "ge" | "nl" => SF | OF,
        "le" | "ng" | "g" | "nle" => ZF | SF | OF,
        _ => return None,
    })
}

/// The entries of slices 1 to 5 (docs/engine/sim-objects/sim-rewrite-objects.md,
/// section 5 "Entries taken over") and the callouts that section names. Their
/// direct callees are added by the walk.
const ENTRIES: &[(u64, &str)] = &[
    (0x0B6F10, "OBJECTS_PRE_PHYSICS"),
    (0x0B7060, "OBJECTS_POST_PHYSICS"),
    (0x0B7150, "OBJECTS_FINALIZE"),
    (0x0BC470, "OBJECT_PRE_UPDATE"),
    (0x0BC820, "OBJECT_POST_UPDATE"),
    (0x108C60, "type update dispatch"),
    (0x108CD0, "type post dispatch"),
    (0x109050, "type pose dispatch"),
    (0x1090D0, "type after-root dispatch"),
    (0x108D90, "OBJECT_FUNCTION_IMPORT"),
    (0x108A90, "type new dispatch"),
    (0x109140, "type node-matrix dispatch"),
    (0x0B7360, "wake"),
    (0x0BAF80, "root ancestor"),
    (0x0BBA20, "wake for post"),
    (0x0BC7B0, "wake children"),
    (0x109580, "early-mover wake"),
    (0x0BAB40, "OBJECT_FUNCTION_VALUE"),
    (0x0BA8C0, "function evaluate"),
    (0x0BCC20, "BASE_OBJECT_IMPORT"),
    (0x0BE8E0, "OBJECT_CHANGE_COLORS"),
    (0x0C6B90, "unit import"),
    (0x0DE3B0, "biped import"),
    (0x0F6D10, "vehicle import"),
    (0x0FF5F0, "weapon import"),
    (0x0FBE70, "projectile import"),
    (0x106D70, "device import"),
    (0x11BD60, "machine and crate import"),
    (0x0BDEF0, "bounds"),
    (0x0BEF30, "attachment refresh"),
    (0x0BE1D0, "node-matrix notify"),
    (0x0BC5E0, "component to object"),
    (0x0BD090, "OBJECT_NODE_MATRICES"),
    (0x0C1400, "lights walk"),
    (0x0C0C80, "LIGHT_RECORD_UPDATE"),
    (0x0C0B00, "light record"),
    (0x0C2D00, "light list"),
    (0x0C3220, "light list"),
    (0x0C3260, "light list"),
];
const CALLOUTS: &[(u64, &str)] = &[
    (0x0B7B40, "object_new"),
    (0x0B83B0, "delete"),
    (0x0B8460, "delete"),
    (0x0B7430, "transform set"),
    (0x0B7740, "transform set"),
    (0x0FD910, "deferred weapon fire"),
    (0x0BF380, "object memory collection"),
    (0x109660, "early-mover record"),
    (0x0A9570, "network transform apply"),
    (0x1CD4E0, "animation"),
    (0x1CED00, "component"),
    (0x1D3920, "component nodes"),
    (0x1D44F0, "component sphere"),
    (0x0BB050, "OBJECT_SPATIAL_VISIT"),
    (0x0D5DE0, "OBJECT_DAMAGE_UPDATE"),
    (0x0B87B0, "partition disconnect"),
    (0x0B8600, "partition connect"),
    (0x0B8C00, "node matrices of"),
    (0x13BB90, "function source"),
    (0x0BAEB0, "object iterator next"),
    (0x0FD980, "weapon fire triggers"),
];

/// The built-in entries in order, without the table padding.
fn entry_addrs() -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for &(a, _) in ENTRIES {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

fn callout_addrs() -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for &(a, _) in CALLOUTS {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// One decoded instruction: size in bytes, mnemonic (with a `rep` prefix) and
/// the operand text.
type Ins = (usize, String, String);

/// Decoded instructions by address, fetched from `h2 disasm` on demand.
struct Image {
    h2: PathBuf,
    repo: PathBuf,
    chunk: usize,
    ins: HashMap<u64, Ins>,
    ret_pops: HashMap<u64, Option<u32>>,
    /// The first `h2 disasm` failure; the walk sees missing code after it.
    failed: Option<String>,
}

fn parse_line(line: &str) -> Option<(u64, usize, String)> {
    let line = line.trim();
    let rest = line.strip_prefix("0x")?;
    let (addr, rest) = rest.split_once(char::is_whitespace)?;
    if addr.is_empty() || !addr.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rest = rest.trim_start();
    let (bytes, text) = rest.split_once(char::is_whitespace)?;
    if bytes.is_empty() || !bytes.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((u64::from_str_radix(addr, 16).ok()?, bytes.len() / 2, text.trim().to_string()))
}

impl Image {
    fn fetch(&mut self, addr: u64) {
        if self.failed.is_some() {
            return;
        }
        let out = Command::new(&self.h2)
            .arg("disasm")
            .arg(format!("{addr:#x}"))
            .arg(self.chunk.to_string())
            .current_dir(&self.repo)
            .output();
        let out = match out {
            Ok(o) => o,
            Err(e) => {
                self.failed = Some(format!("running {}: {e}", self.h2.display()));
                return;
            }
        };
        if !out.status.success() {
            self.failed = Some(format!("h2 disasm {addr:#x}: {}", String::from_utf8_lossy(&out.stderr).trim()));
            return;
        }
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let Some((a, size, text)) = parse_line(line) else { continue };
            let (mut mn, mut ops) = match text.split_once(' ') {
                Some((m, o)) => (m.to_string(), o.to_string()),
                None => (text.clone(), String::new()),
            };
            if matches!(mn.as_str(), "rep" | "repe" | "repne" | "lock" | "repz" | "repnz") {
                let (mn2, ops2) = match ops.split_once(' ') {
                    Some((m, o)) => (m.to_string(), o.to_string()),
                    None => (ops.clone(), String::new()),
                };
                mn = format!("{mn} {mn2}");
                ops = ops2;
            }
            self.ins.entry(a).or_insert((size, mn, ops.trim().to_string()));
        }
    }

    fn at(&mut self, addr: u64) -> Option<Ins> {
        if !self.ins.contains_key(&addr) {
            self.fetch(addr);
        }
        self.ins.get(&addr).cloned()
    }

    /// Instructions decoded linearly from `start` up to `end` (exclusive).
    fn linear(&mut self, start: u64, end: u64) -> Vec<(u64, Ins)> {
        let mut out = Vec::new();
        let mut a = start;
        while a < end {
            let Some(i) = self.at(a) else { break };
            let size = i.0 as u64;
            out.push((a, i));
            a += size;
        }
        out
    }

    /// Is there an `int3` between `start` and `end`?
    fn int3_between(&mut self, start: u64, end: u64) -> bool {
        self.linear(start, end).iter().any(|(_, i)| i.1 == "int3")
    }
}

fn split_ops(ops: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in ops.chars() {
        if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth -= 1;
        }
        if ch == ',' && depth == 0 {
            parts.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

fn reg_of(op: &str) -> Option<Reg> {
    sub(op.trim())
}

fn mem_regs(op: &str) -> Vec<Reg> {
    let (Some(open), Some(close)) = (op.find('['), op.rfind(']')) else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    op[open + 1..close]
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter_map(sub)
        .collect()
}

/// A branch or call target: `[short ]<UPPERCASE HEX>h`.
fn target_of(op: &str) -> Option<u64> {
    let mut s = op.trim();
    if let Some(rest) = s.strip_prefix("short") {
        if rest.starts_with(char::is_whitespace) {
            s = rest.trim_start();
        }
    }
    let body = s.strip_suffix('h')?;
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b)) {
        return None;
    }
    u64::from_str_radix(body, 16).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Jcc,
    Jmp,
    Call,
    Ret,
    Stop,
    Ijmp,
}

struct Fx {
    reads: Vec<Reg>,
    writes: Vec<Reg>,
    fr: u8,
    fw: u8,
    kind: Kind,
    tgt: Option<u64>,
}

fn mk(reads: Vec<Reg>, writes: Vec<Reg>, fr: u8, fw: u8, kind: Kind, tgt: Option<u64>) -> Fx {
    Fx { reads, writes, fr, fw, kind, tgt }
}

fn plain(reads: Vec<Reg>, writes: Vec<Reg>, fr: u8, fw: u8) -> Fx {
    mk(reads, writes, fr, fw, Kind::Plain, None)
}

fn base_of(mn: &str) -> &str {
    mn.split_whitespace().last().unwrap_or("")
}

fn all_regs() -> Vec<Reg> {
    (0..REGS.len()).map(|i| (i, 7u8)).collect()
}

const ALU_RW: &[&str] = &[
    "add", "sub", "and", "or", "xor", "adc", "sbb", "shl", "shr", "sar", "sal", "rol", "ror", "rcl", "rcr", "neg", "not", "inc",
    "dec", "bswap", "xadd",
];
const WRITE_ONLY: &[&str] = &[
    "mov", "movzx", "movsx", "lea", "movd", "cvttss2si", "cvtss2si", "cvttsd2si", "cvtsd2si", "pextrw", "pmovmskb", "movmskps",
    "movmskpd", "movss", "movaps", "movups", "movq", "movdqa", "cvtsi2ss", "cvtsi2sd", "movlps", "movhps",
];
const FLAG_ALL: &[&str] = &[
    "add", "sub", "and", "or", "xor", "adc", "sbb", "cmp", "test", "neg", "shl", "shr", "sar", "sal", "imul", "mul", "div", "idiv",
    "comiss", "ucomiss", "comisd", "ucomisd", "bsf", "bsr", "xadd", "cmpxchg", "sahf", "fcomi", "fcomip", "fucomi", "fucomip",
    "popfd", "popf",
];

/// What one instruction reads and writes, and how it ends a path.
fn effects(mn: &str, ops: &str) -> Fx {
    let p = split_ops(ops);
    let regs: Vec<Option<Reg>> = p.iter().map(|o| reg_of(o)).collect();
    let rg = |i: usize| -> Option<Reg> { regs.get(i).copied().flatten() };
    let mut reads: Vec<Reg> = Vec::new();
    let mut writes: Vec<Reg> = Vec::new();
    let mut fr: u8 = 0;
    let mut fw: u8 = 0;
    let base = base_of(mn);
    for o in &p {
        reads.extend(mem_regs(o));
    }
    if mn.starts_with("rep") && mn.split_whitespace().count() > 1 {
        reads.push((1, 7));
        writes.push((1, 7));
    }
    let is_string = matches!(
        base,
        "stosd" | "stosb" | "stosw" | "lodsd" | "lodsb" | "lodsw" | "movsb" | "movsw" | "cmpsb" | "cmpsw" | "scasb" | "scasw" | "scasd"
    ) || (matches!(base, "movsd" | "cmpsd") && p.iter().all(|o| o.starts_with('[') || o.contains("ptr [")));
    if is_string {
        fr |= DF;
        let width: u8 = match base.chars().last() {
            Some('b') => 1,
            Some('w') => 3,
            _ => 7,
        };
        if base.starts_with("stos") {
            reads.extend([(7, 7), (0, width)]);
            writes.push((7, 7));
        } else if base.starts_with("lods") {
            reads.push((6, 7));
            writes.extend([(6, 7), (0, 7)]);
        } else if base.starts_with("movs") {
            reads.extend([(6, 7), (7, 7)]);
            writes.extend([(6, 7), (7, 7)]);
        } else {
            reads.extend([(6, 7), (7, 7), (0, 7)]);
            writes.extend([(6, 7), (7, 7)]);
            fw |= ARITH;
        }
        return plain(reads, writes, fr, fw);
    }

    if base == "int3" || base == "hlt" || base == "ud2" {
        return mk(reads, writes, fr, fw, Kind::Stop, None);
    }
    if base == "ret" || base == "retn" {
        reads.push((ESP, 7));
        return mk(reads, writes, fr, fw, Kind::Ret, None);
    }
    if base == "jmp" {
        let t = p.first().and_then(|o| target_of(o));
        if t.is_none() {
            reads.extend(rg(0));
            return mk(reads, writes, fr, fw, Kind::Ijmp, None);
        }
        return mk(reads, writes, fr, fw, Kind::Jmp, t);
    }
    if base == "call" {
        let t = p.first().and_then(|o| target_of(o));
        if t.is_none() {
            reads.extend(rg(0));
        }
        reads.push((ESP, 7));
        return mk(reads, writes, fr, ALL_FLAGS & !DF, Kind::Call, t);
    }
    if let Some(cc) = base.strip_prefix('j') {
        if let Some(f) = cc_reads(cc) {
            return mk(reads, writes, f, fw, Kind::Jcc, p.first().and_then(|o| target_of(o)));
        }
    }
    if base == "jecxz" || base == "jcxz" {
        reads.push((1, 7));
        return mk(reads, writes, fr, fw, Kind::Jcc, p.first().and_then(|o| target_of(o)));
    }
    if base == "loop" || base == "loope" || base == "loopne" {
        if base != "loop" {
            fr |= ZF;
        }
        reads.push((1, 7));
        writes.push((1, 7));
        return mk(reads, writes, fr, fw, Kind::Jcc, p.first().and_then(|o| target_of(o)));
    }
    if let Some(cc) = base.strip_prefix("set") {
        if let Some(f) = cc_reads(cc) {
            writes.extend(rg(0));
            return plain(reads, writes, f, fw);
        }
    }
    if let Some(cc) = base.strip_prefix("cmov") {
        if let Some(f) = cc_reads(cc) {
            if let Some(d) = rg(0) {
                reads.push(d);
                writes.push(d);
            }
            reads.extend(rg(1));
            return plain(reads, writes, f, fw);
        }
    }

    if base == "push" {
        reads.extend(rg(0));
        reads.push((ESP, 7));
        writes.push((ESP, 7));
        return plain(reads, writes, fr, fw);
    }
    if base == "pop" {
        writes.extend(rg(0));
        reads.push((ESP, 7));
        writes.push((ESP, 7));
        return plain(reads, writes, fr, fw);
    }
    if base == "pushfd" || base == "pushf" {
        reads.push((ESP, 7));
        writes.push((ESP, 7));
        return plain(reads, writes, ALL_FLAGS, fw);
    }
    if base == "popfd" || base == "popf" {
        reads.push((ESP, 7));
        writes.push((ESP, 7));
        return plain(reads, writes, fr, ALL_FLAGS);
    }
    if base == "pushad" || base == "pusha" {
        reads.extend(all_regs());
        writes.push((ESP, 7));
        return plain(reads, writes, fr, fw);
    }
    if base == "popad" || base == "popa" {
        reads.push((ESP, 7));
        writes.extend(all_regs());
        return plain(reads, writes, fr, fw);
    }
    if base == "leave" {
        reads.push((5, 7));
        writes.extend([(ESP, 7), (5, 7)]);
        return plain(reads, writes, fr, fw);
    }
    if matches!(base, "nop" | "fnop" | "wait" | "fwait" | "pause" | "prefetchnta" | "prefetcht0") {
        return plain(reads, writes, fr, fw);
    }
    if base == "cld" || base == "std" {
        return plain(reads, writes, fr, DF);
    }
    if base == "clc" || base == "stc" {
        return plain(reads, writes, fr, CF);
    }
    if base == "cmc" {
        return plain(reads, writes, CF, CF);
    }
    if base == "lahf" {
        writes.push((0, 2));
        return plain(reads, writes, ARITH & !OF, fw);
    }
    if base == "sahf" {
        reads.push((0, 2));
        return plain(reads, writes, fr, ARITH & !OF);
    }
    if base == "cdq" || base == "cltd" {
        reads.push((0, 7));
        writes.push((2, 7));
        return plain(reads, writes, fr, fw);
    }
    if base == "cwde" || base == "cwtl" {
        reads.push((0, 3));
        writes.push((0, 7));
        return plain(reads, writes, fr, fw);
    }
    if base == "cbw" {
        reads.push((0, 1));
        writes.push((0, 3));
        return plain(reads, writes, fr, fw);
    }
    if (base == "fnstsw" || base == "fstsw") && p.first().is_some_and(|o| o == "ax") {
        writes.push((0, 3));
        return plain(reads, writes, fr, fw);
    }
    if matches!(base, "mul" | "imul" | "div" | "idiv") && p.len() == 1 {
        let r = rg(0);
        let width: u8 = match r {
            Some(r) => r.1,
            None => {
                if p[0].contains("byte ptr") {
                    1
                } else {
                    7
                }
            }
        };
        reads.extend(r);
        let divide = base == "div" || base == "idiv";
        if width == 1 {
            reads.push((0, if divide { 3 } else { 1 }));
            writes.push((0, 3));
        } else {
            reads.push((0, 7));
            if divide {
                reads.push((2, 7));
            }
            writes.extend([(0, 7), (2, 7)]);
        }
        return plain(reads, writes, fr, ARITH);
    }
    if base == "imul" && p.len() == 3 {
        reads.extend(rg(1));
        writes.extend(rg(0));
        return plain(reads, writes, fr, ARITH);
    }
    if base == "xchg" {
        for r in regs.iter().flatten() {
            reads.push(*r);
            writes.push(*r);
        }
        return plain(reads, writes, fr, fw);
    }
    if base == "cmpxchg" {
        reads.push((0, 7));
        writes.push((0, 7));
        reads.extend(regs.iter().flatten().copied());
        writes.extend(rg(0));
        return plain(reads, writes, fr, ARITH);
    }

    if base == "cmp" || base == "test" || base == "bt" {
        reads.extend(regs.iter().flatten().copied());
        return plain(reads, writes, fr, if base == "bt" { CF } else { ARITH });
    }
    if base == "bts" || base == "btr" || base == "btc" {
        reads.extend(regs.iter().flatten().copied());
        writes.extend(rg(0));
        return plain(reads, writes, fr, CF);
    }

    if WRITE_ONLY.contains(&base) {
        // mov reg,reg with the same register is padding.
        if p.len() == 2 && base == "mov" {
            if let (Some(a), Some(b)) = (rg(0), rg(1)) {
                if a == b {
                    return plain(Vec::new(), Vec::new(), fr, fw);
                }
            }
        }
        if base == "lea" && p.len() >= 2 {
            if let Some(d) = rg(0) {
                if mem_regs(&p[1]) == vec![d] && lea_self(&p[0], &p[1]) {
                    return plain(Vec::new(), Vec::new(), fr, fw);
                }
            }
        }
        if p.len() >= 2 {
            reads.extend(rg(1));
        }
        if !p.is_empty() {
            writes.extend(rg(0));
        }
        return plain(reads, writes, fr, fw);
    }

    if ALU_RW.contains(&base) || base == "shld" || base == "shrd" {
        let d = rg(0);
        let s = rg(1);
        let same = d.is_some() && d == s && p.len() == 2;
        if same && (base == "xor" || base == "sub") {
            writes.extend(d);
            return plain(reads, writes, fr, ARITH);
        }
        if d.is_some()
            && p.len() == 2
            && ((base == "or" && (p[1].to_uppercase() == "0FFFFFFFFH" || p[1] == "-1")) || (base == "and" && (p[1] == "0" || p[1] == "0h")))
        {
            writes.extend(d);
            return plain(reads, writes, fr, ARITH);
        }
        if same && base == "sbb" {
            writes.extend(d);
            return plain(reads, writes, CF, ARITH);
        }
        if let Some(d) = d {
            reads.push(d);
            writes.push(d);
        }
        reads.extend(regs.iter().skip(1).flatten().copied());
        if matches!(base, "adc" | "sbb" | "rcl" | "rcr") {
            fr |= CF;
        }
        fw = match base {
            "inc" | "dec" => ARITH & !CF,
            "not" | "bswap" => 0,
            "rol" | "ror" | "rcl" | "rcr" => CF | OF,
            _ => ARITH,
        };
        return plain(reads, writes, fr, fw);
    }

    // Everything else (SSE, x87, cpuid...): integer registers only through
    // memory operands; the flag writers we know of.
    if FLAG_ALL.contains(&base) {
        fw = ARITH;
    }
    if base == "cpuid" {
        reads.push((0, 7));
        reads.push((1, 7));
        writes.extend([(0, 7), (3, 7), (1, 7), (2, 7)]);
    }
    if base == "rdtsc" {
        writes.extend([(0, 7), (2, 7)]);
    }
    for r in regs.iter().skip(1).flatten() {
        reads.push(*r);
    }
    if let Some(r) = rg(0) {
        if base != "movd" {
            // an instruction with an integer destination we do not model: read and write
            reads.push(r);
            writes.push(r);
        }
    }
    plain(reads, writes, fr, fw)
}

/// `lea r, [r]` and `lea r, [r+0]`: padding.
fn lea_self(dst: &str, mem: &str) -> bool {
    let Some(inner) = mem.strip_prefix('[').and_then(|m| m.strip_suffix(']')) else {
        return false;
    };
    let Some(rest) = inner.trim_start().strip_prefix(dst) else {
        return false;
    };
    let after = rest.trim_start();
    if after.is_empty() {
        return true;
    }
    match after.strip_prefix('+') {
        Some(t) => {
            let t = t.trim_start();
            t == "0" || t == "0h"
        }
        None => false,
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum CallKey {
    Addr(u64),
    Indirect(u64),
}

impl CallKey {
    /// The order the table prints in: by the key's text.
    fn sort_text(&self) -> String {
        match self {
            CallKey::Addr(a) => a.to_string(),
            CallKey::Indirect(a) => format!("indirect at {a:#x}"),
        }
    }
}

#[derive(Default)]
struct Walk {
    /// Register -> byte mask read before written.
    live: [u8; 8],
    flags: u8,
    /// Registers pushed before being written: saved for the caller, not used.
    saved: u8,
    /// Call target -> registers fully unwritten at it.
    calls: HashMap<CallKey, u8>,
    /// Registers unwritten at some `ret`.
    rets: u8,
    tails: BTreeMap<u64, u8>,
    ijmps: BTreeSet<u64>,
    truncated: usize,
    /// (call address, return address, target).
    sites: Vec<(u64, u64, Option<u64>)>,
    steps: usize,
}

/// Is `push reg` (reg not yet written) a save of the caller's value rather
/// than an argument? Look ahead on the straight-line code: a save sees every
/// part of reg it later reads written first, and no call before reg is fully
/// written.
fn is_save(img: &mut Image, mut addr: u64, reg: usize) -> bool {
    let mut done: u8 = 0;
    for _ in 0..24 {
        let Some((size, mn, ops)) = img.at(addr) else {
            return true;
        };
        let fx = effects(&mn, &ops);
        if mn == "push" && reg_of(&ops).is_some_and(|r| r.0 == reg) && done != 7 {
            return false;
        }
        if fx.reads.iter().any(|&(r, m)| r == reg && m & !done != 0) {
            return false;
        }
        if fx.kind == Kind::Call {
            return done == 7;
        }
        for &(r, m) in &fx.writes {
            if r == reg {
                done |= m;
            }
        }
        if done == 7 {
            return true;
        }
        if fx.kind != Kind::Plain {
            return true;
        }
        addr += size as u64;
    }
    true
}

fn parse_hex_ret(ops: &str) -> u32 {
    let s = ops.trim().trim_end_matches('h');
    u32::from_str_radix(s, 16).unwrap_or(0)
}

/// Bytes a callee pops on return (`ret N`), or `None` when its returns
/// disagree or none was found.
fn ret_pop(img: &mut Image, f: u64, known: &HashSet<u64>) -> Option<u32> {
    if let Some(v) = img.ret_pops.get(&f) {
        return *v;
    }
    let mut pops: BTreeSet<u32> = BTreeSet::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut stack = vec![f];
    while let Some(a) = stack.pop() {
        if seen.len() >= 20000 {
            break;
        }
        if !seen.insert(a) {
            continue;
        }
        let Some((size, mn, ops)) = img.at(a) else { continue };
        let fx = effects(&mn, &ops);
        match fx.kind {
            Kind::Ret => {
                pops.insert(if ops.is_empty() { 0 } else { parse_hex_ret(&ops) });
                continue;
            }
            Kind::Stop | Kind::Ijmp => continue,
            Kind::Jmp => {
                let Some(tgt) = fx.tgt else { continue };
                if tgt < f || (known.contains(&tgt) && tgt != f) || tgt - f > 0x8000 || img.int3_between(f, tgt) {
                    continue;
                }
                stack.push(tgt);
                continue;
            }
            Kind::Jcc => {
                if let Some(t) = fx.tgt {
                    stack.push(t);
                }
            }
            _ => {}
        }
        stack.push(a + size as u64);
    }
    let v = if pops.len() == 1 { pops.iter().next().copied() } else { None };
    img.ret_pops.insert(f, v);
    v
}

fn is_hex_imm(s: &str) -> bool {
    let body = s.strip_suffix('h').unwrap_or(s);
    let mut chars = body.chars();
    match chars.next() {
        Some(c) if c.is_ascii_digit() => chars.all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)),
        _ => false,
    }
}

/// Change of esp by one instruction, `None` when not known. An indirect call
/// is taken to pop the `args` dwords pushed since the last call (stdcall, as
/// the type callbacks are): the pushes in the run of push, mov and lea
/// instructions that ends at the call.
fn esp_delta(img: &mut Image, mn: &str, ops: &str, kind: Kind, tgt: Option<u64>, known: &HashSet<u64>, args: i32) -> Option<i32> {
    let p = split_ops(ops);
    let base = base_of(mn);
    match base {
        "push" | "pushfd" | "pushf" => return Some(-4),
        "pop" | "popfd" | "popf" => return Some(4),
        "pushad" | "pusha" => return Some(-32),
        "popad" | "popa" => return Some(32),
        _ => {}
    }
    if kind == Kind::Call {
        return match tgt {
            Some(t) => ret_pop(img, t, known).map(|n| n as i32),
            None => Some(4 * args),
        };
    }
    if p.len() == 2 && p[0] == "esp" {
        if (base == "sub" || base == "add") && is_hex_imm(&p[1]) {
            let v = i32::from_str_radix(p[1].strip_suffix('h').unwrap_or(&p[1]), 16).ok()?;
            return Some(if base == "sub" { -v } else { v });
        }
        if base == "lea" && p[1] == "[esp]" {
            return Some(0);
        }
        return None;
    }
    if base == "leave" {
        return None;
    }
    Some(0)
}

fn out_of_function(img: &mut Image, known: &HashSet<u64>, start: u64, t: u64, cache: &mut HashMap<u64, bool>) -> bool {
    if t < start || (known.contains(&t) && t != start) {
        return true;
    }
    if t - start > 0x8000 {
        return true;
    }
    if let Some(v) = cache.get(&t) {
        return *v;
    }
    let v = img.int3_between(start, t);
    cache.insert(t, v);
    v
}

type Slots = Vec<(i32, usize, u64)>;
type State = (u64, [u8; 8], u8, Option<i32>, Slots, i32, usize);

/// Read-before-write from `start`.
///
/// A `push` of a register not yet written is a save, not a read, when the
/// same slot is popped back into the same register on some path (esp is
/// tracked through pushes, pops, `sub`/`add esp,imm` and the callees'
/// `ret N`). Where esp is lost (an indirect call, a frame pointer), the
/// straight-line look-ahead in `is_save` decides.
fn walk(img: &mut Image, start: u64, limit: usize, known: &HashSet<u64>) -> Walk {
    const MAX_STATES: usize = 60000;
    let mut res = Walk::default();
    let mut seen: HashSet<(u64, [u8; 8], u8, Option<i32>, Slots, i32)> = HashSet::new();
    let mut sites: BTreeMap<u64, (u64, Option<u64>)> = BTreeMap::new();
    let mut pushes: Vec<(u64, usize)> = Vec::new(); // push addr -> register
    let mut confirmed: HashSet<u64> = HashSet::new(); // push addrs popped back into their register
    let mut padding_cache: HashMap<u64, bool> = HashMap::new();

    // State: addr, defined masks, defined flags, esp offset (None: lost),
    // saved slots ((offset, reg, push addr), ...), pushed-argument count, depth.
    let mut stack: Vec<State> = vec![(start, [0; 8], 0, Some(0), Vec::new(), 0, 0)];
    while let Some((addr, dm, df, esp, slots, args, depth)) = stack.pop() {
        let key = (addr, dm, df, esp, slots.clone(), args);
        if !seen.insert(key) {
            continue;
        }
        res.steps += 1;
        if res.steps > MAX_STATES {
            res.truncated += 1;
            break;
        }
        if depth >= limit {
            res.truncated += 1;
            continue;
        }
        let Some((size, mn, ops)) = img.at(addr) else {
            res.truncated += 1;
            continue;
        };
        let mut fx = effects(&mn, &ops);
        let mut defs = dm;
        let pr = if mn == "push" || mn == "pop" { reg_of(&ops) } else { None };
        let mut new_slots = slots.clone();
        // Pushes in the run of push/mov/lea that ends at a call: its arguments.
        let nargs = if mn == "push" {
            args + 1
        } else if mn.starts_with("mov") || mn == "lea" {
            args
        } else {
            0
        };
        if mn == "push" {
            if let Some((r, _)) = pr {
                if r != ESP && defs[r] == 0 {
                    pushes.retain(|x| x.0 != addr);
                    pushes.push((addr, r));
                    fx.reads.retain(|x| x.0 != r);
                    if let Some(e) = esp {
                        new_slots.push((e - 4, r, addr));
                    }
                }
            }
        }
        if mn == "pop" {
            if let (Some((r, _)), Some(e)) = (pr, esp) {
                for &(off, sr, pa) in &slots {
                    if off == e && sr == r {
                        confirmed.insert(pa);
                    }
                }
            }
        }
        for &(r, m) in &fx.reads {
            let miss = m & !defs[r];
            if miss != 0 {
                res.live[r] |= miss;
            }
        }
        for (bit, _) in FLAG_NAMES {
            if fx.fr & bit != 0 && df & bit == 0 {
                res.flags |= bit;
            }
        }
        let unwritten = |defs: &[u8; 8]| -> u8 {
            let mut m = 0u8;
            for r in 0..REGS.len() {
                if r != ESP && defs[r] != 7 {
                    m |= 1 << r;
                }
            }
            m
        };
        if fx.kind == Kind::Call {
            let name = match fx.tgt {
                Some(t) => CallKey::Addr(t),
                None => CallKey::Indirect(addr),
            };
            *res.calls.entry(name).or_insert(0) |= unwritten(&defs);
            sites.insert(addr, (addr + size as u64, fx.tgt));
        }
        for &(r, m) in &fx.writes {
            defs[r] |= m;
        }
        let d = esp_delta(img, &mn, &ops, fx.kind, fx.tgt, known, args);
        let nesp = match (esp, d) {
            (Some(e), Some(d)) => Some(e + d),
            _ => None,
        };
        match nesp {
            None => new_slots.clear(),
            Some(n) => new_slots.retain(|x| x.0 >= n),
        }
        let df2 = df | fx.fw;
        let nxt = addr + size as u64;
        let done = new_slots.is_empty()
            && (0..REGS.len()).all(|r| r == ESP || defs[r] == 7)
            && df2 & ARITH == ARITH
            && (df2 & DF != 0 || res.flags & DF != 0);
        match fx.kind {
            Kind::Stop => continue,
            Kind::Ret => {
                res.rets |= unwritten(&defs);
                continue;
            }
            Kind::Ijmp => {
                res.ijmps.insert(addr);
                continue;
            }
            Kind::Jmp => {
                let Some(t) = fx.tgt else { continue };
                if out_of_function(img, known, start, t, &mut padding_cache) {
                    *res.tails.entry(t).or_insert(0) |= unwritten(&defs);
                    continue;
                }
                if !done {
                    stack.push((t, defs, df2, nesp, new_slots, nargs, depth + 1));
                }
                continue;
            }
            _ => {}
        }
        if done {
            continue;
        }
        if fx.kind == Kind::Jcc {
            if let Some(t) = fx.tgt {
                stack.push((t, defs, df2, nesp, new_slots.clone(), nargs, depth + 1));
            }
        }
        stack.push((nxt, defs, df2, nesp, new_slots, nargs, depth + 1));
    }
    for (pa, r) in pushes {
        let size = img.at(pa).map_or(0, |i| i.0 as u64);
        if confirmed.contains(&pa) || is_save(img, pa + size, r) {
            res.saved |= 1 << r;
        } else {
            res.live[r] = 7;
        }
    }
    res.sites = sites.into_iter().map(|(a, (r, t))| (a, r, t)).collect();
    res
}

/// Every call in the function body: a walk that never stops early.
fn all_sites(img: &mut Image, start: u64, known: &HashSet<u64>) -> Vec<(u64, u64, Option<u64>)> {
    let mut sites: BTreeMap<u64, (u64, Option<u64>)> = BTreeMap::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut stack = vec![start];
    while let Some(a) = stack.pop() {
        if seen.contains(&a) || seen.len() > 20000 {
            continue;
        }
        seen.insert(a);
        let Some((size, mn, ops)) = img.at(a) else { continue };
        let fx = effects(&mn, &ops);
        if matches!(fx.kind, Kind::Stop | Kind::Ret | Kind::Ijmp) {
            continue;
        }
        if fx.kind == Kind::Call {
            sites.insert(a, (a + size as u64, fx.tgt));
        }
        if fx.kind == Kind::Jmp {
            let Some(t) = fx.tgt else { continue };
            if t < start || (known.contains(&t) && t != start) {
                continue;
            }
            if t - start > 0x8000 || img.int3_between(start, t) {
                continue;
            }
            stack.push(t);
            continue;
        }
        if fx.kind == Kind::Jcc {
            if let Some(t) = fx.tgt {
                stack.push(t);
            }
        }
        stack.push(a + size as u64);
    }
    sites.into_iter().map(|(a, (r, t))| (a, r, t)).collect()
}

fn fmt_regs(live: &[u8; 8]) -> String {
    let mut out: Vec<String> = Vec::new();
    for (i, r) in REGS.iter().enumerate() {
        let m = live[i];
        if i == ESP || m == 0 {
            continue;
        }
        if m == 7 {
            out.push((*r).to_string());
            continue;
        }
        let mut parts: Vec<String> = Vec::new();
        let second = r.as_bytes()[1] as char;
        if "abcd".contains(second) {
            let low = match m & 3 {
                1 => Some(format!("{second}l")),
                2 => Some(format!("{second}h")),
                3 => Some(format!("{second}x")),
                _ => None,
            };
            parts.extend(low);
        } else if m & 3 != 0 {
            parts.push(r[1..].to_string());
        }
        if m & 4 != 0 {
            parts.push(format!("{r}[31:16]"));
        }
        out.push(parts.join("+"));
    }
    if out.is_empty() { "none".to_string() } else { out.join(" ") }
}

fn fmt_set(s: u8) -> String {
    let v: Vec<&str> = REGS.iter().enumerate().filter(|(i, _)| s & (1 << i) != 0).map(|(_, r)| *r).collect();
    if v.is_empty() { "none".to_string() } else { v.join(" ") }
}

fn fmt_flags(f: u8) -> String {
    let v: Vec<&str> = FLAG_NAMES.iter().filter(|(b, _)| f & b != 0).map(|(_, n)| *n).collect();
    if v.is_empty() { "none".to_string() } else { v.join(" ") }
}

fn name_of(a: u64, names: &HashMap<u64, &str>) -> String {
    match names.get(&a) {
        Some(n) => format!("{a:x} {n}"),
        None => format!("{a:x}"),
    }
}

fn default_repo() -> PathBuf {
    let out = Command::new("git").args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output();
    if let Ok(o) = out {
        if o.status.success() {
            let common = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if let Some(main) = Path::new(&common).parent() {
                if main.join("disc").join("default.xbe").exists() {
                    return main.to_path_buf();
                }
            }
        }
    }
    std::env::current_dir().unwrap_or_default()
}

fn default_h2() -> PathBuf {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let c = dir.join("h2");
            if c.is_file() {
                return c;
            }
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".cargo/bin/h2")
}

fn parse_hex_arg(s: &str) -> Result<u64> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u64::from_str_radix(t, 16).with_context(|| format!("{s} is not a hex address"))
}

const USAGE: &str = "usage: cargo xtask probe sim-liveness [options] [ENTRY ...]
  ENTRY            entry addresses (hex); default: the built-in list
  --h2 PATH        the h2 binary (default: h2 on PATH, else ~/.cargo/bin/h2)
  --repo DIR       checkout holding disc/default.xbe (default: the main checkout)
  --max-path N     instructions per path (default 400)
  --chunk N        instructions per h2 disasm call (default 400)
  --text           plain text with call details
  --no-callees     do not add direct callees
  --no-sites       skip the call-site table
";

pub fn run(args: &[String]) -> Result<bool> {
    let mut h2: Option<PathBuf> = None;
    let mut repo: Option<PathBuf> = None;
    let mut max_path = 400usize;
    let mut chunk = 400usize;
    let mut text = false;
    let mut no_callees = false;
    let mut no_sites = false;
    let mut entries: Vec<u64> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String> {
            match &inline {
                Some(v) => Ok(v.clone()),
                None => Ok(it.next().with_context(|| format!("{name} needs a value"))?.clone()),
            }
        };
        match flag {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(true);
            }
            "--h2" => h2 = Some(PathBuf::from(value("--h2")?)),
            "--repo" => repo = Some(PathBuf::from(value("--repo")?)),
            "--max-path" => max_path = value("--max-path")?.parse().context("--max-path takes a number")?,
            "--chunk" => chunk = value("--chunk")?.parse().context("--chunk takes a number")?,
            "--text" => text = true,
            "--no-callees" => no_callees = true,
            "--no-sites" => no_sites = true,
            f if f.starts_with('-') => bail!("unknown option {f}\n\n{USAGE}"),
            _ => entries.push(parse_hex_arg(a)?),
        }
    }

    let mut img = Image {
        h2: h2.unwrap_or_else(default_h2),
        repo: repo.unwrap_or_else(default_repo),
        chunk,
        ins: HashMap::new(),
        ret_pops: HashMap::new(),
        failed: None,
    };
    let mut names: HashMap<u64, &str> = HashMap::new();
    for &(a, n) in CALLOUTS {
        names.insert(a, n);
    }
    for &(a, n) in ENTRIES {
        names.insert(a, n);
    }
    let known: HashSet<u64> = names.keys().copied().collect();
    let roots: Vec<u64> = if entries.is_empty() { entry_addrs() } else { entries.clone() };
    let mut callees: Vec<u64> = Vec::new();
    let mut site_rows: Vec<(u64, u64, u64, Option<u64>, Walk)> = Vec::new();
    if !no_sites {
        for &e in &roots {
            for (call, ret, tgt) in all_sites(&mut img, e, &known) {
                let r = walk(&mut img, ret, max_path, &known);
                site_rows.push((e, call, ret, tgt, r));
                if let Some(t) = tgt {
                    if !roots.contains(&t) && !callees.contains(&t) {
                        callees.push(t);
                    }
                }
            }
        }
    }
    let mut entry_list = roots.clone();
    if entries.is_empty() {
        for c in callout_addrs() {
            if !entry_list.contains(&c) {
                entry_list.push(c);
            }
        }
    }
    if !no_callees {
        for c in &callees {
            if !entry_list.contains(c) {
                entry_list.push(*c);
            }
        }
    }
    let entry_rows: Vec<(u64, Walk)> = entry_list.iter().map(|&e| (e, walk(&mut img, e, max_path, &known))).collect();
    if let Some(err) = &img.failed {
        bail!("{err}");
    }

    if text {
        for (e, r) in &entry_rows {
            println!(
                "entry {}: reads {}; flags {}; saved {}; ret with unwritten {}; ijmp {}; truncated {}",
                name_of(*e, &names),
                fmt_regs(&r.live),
                fmt_flags(r.flags),
                fmt_set(r.saved),
                fmt_set(r.rets),
                r.ijmps.len(),
                r.truncated
            );
            let mut calls: Vec<(&CallKey, &u8)> = r.calls.iter().collect();
            calls.sort_by_key(|(k, _)| k.sort_text());
            for (t, s) in calls {
                let tn = match t {
                    CallKey::Addr(a) => name_of(*a, &names),
                    CallKey::Indirect(a) => format!("indirect at {a:#x}"),
                };
                println!("    reaches call {tn} with unwritten {}", fmt_set(*s));
            }
            for (t, s) in &r.tails {
                println!("    tail jmp {} with unwritten {}", name_of(*t, &names), fmt_set(*s));
            }
        }
        for (e, call, ret, tgt, r) in &site_rows {
            let tn = match tgt {
                Some(t) => name_of(*t, &names),
                None => "indirect".to_string(),
            };
            println!(
                "site in {e:x}: call {call:x} -> {tn}, returns to {ret:x}: reads {}; flags {}; to ret unwritten {}; ijmp {}; truncated {}",
                fmt_regs(&r.live),
                fmt_flags(r.flags),
                fmt_set(r.rets),
                r.ijmps.len(),
                r.truncated
            );
        }
        return Ok(true);
    }

    println!("| Entry | Reads before writing | Flags read | Saved and restored | Reaches `ret` with unwritten | Notes |");
    println!("|---|---|---|---|---|---|");
    for (e, r) in &entry_rows {
        let mut notes: Vec<String> = Vec::new();
        if !r.ijmps.is_empty() {
            notes.push(format!("{} indirect jmp", r.ijmps.len()));
        }
        if r.truncated > 0 {
            notes.push("truncated".to_string());
        }
        if !r.tails.is_empty() {
            let t: Vec<String> = r.tails.keys().map(|t| format!("`{t:x}`")).collect();
            notes.push(format!("tail {}", t.join(", ")));
        }
        let label = match names.get(e) {
            Some(n) => format!(" {n}"),
            None => String::new(),
        };
        println!(
            "| `{e:x}`{label} | {} | {} | {} | {} | {} |",
            fmt_regs(&r.live),
            fmt_flags(r.flags),
            fmt_set(r.saved),
            fmt_set(r.rets),
            notes.join("; ")
        );
    }
    if !site_rows.is_empty() {
        println!();
        println!("| In | Call | Returns to | Callee | After return, reads | Flags | Reaches `ret` with unwritten |");
        println!("|---|---|---|---|---|---|---|");
        for (e, call, ret, tgt, r) in &site_rows {
            let tn = match tgt {
                Some(t) => format!("`{t:x}`"),
                None => "indirect".to_string(),
            };
            let mut note = if r.truncated > 0 { " (truncated)".to_string() } else { String::new() };
            if !r.ijmps.is_empty() {
                note.push_str(&format!(" ({} indirect jmp)", r.ijmps.len()));
            }
            println!(
                "| `{e:x}` | `{call:x}` | `{ret:x}` | {tn} | {}{note} | {} | {} |",
                fmt_regs(&r.live),
                fmt_flags(r.flags),
                fmt_set(r.rets)
            );
        }
    }
    Ok(true)
}
