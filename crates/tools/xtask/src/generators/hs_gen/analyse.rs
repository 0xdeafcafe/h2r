//! The shape analysis: one evaluator's disassembly walked linearly (the
//! unpack, the loads, the calls, the answer), and the checks that decide
//! whether its leaf can be a guest call.

use std::collections::{HashMap, HashSet};
use std::process::Command;

use anyhow::{Context, Result, anyhow};

use super::super::crash_census::scan::{is_space, is_word};

pub const UNPACK: i64 = 0x209D50;
pub const ANSWER: i64 = 0x209AE0;

pub const XMM: [&str; 8] = ["xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7"];
pub const REGS32: [&str; 6] = ["eax", "ecx", "edx", "ebx", "esi", "edi"];
/// The registers a leaf call can take inputs in, in the order its Rust parameters follow.
pub const CALL_ORDER: [&str; 14] =
    ["ecx", "edx", "eax", "esi", "edi", "ebx", "xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7"];
const SAVED: [&str; 4] = ["ebx", "esi", "edi", "ebp"];
const WRITES: [&str; 14] = [
    "mov", "movzx", "movsx", "lea", "movss", "movd", "movaps", "cvtsi2ss", "cvttss2si", "pop", "setne", "sete", "setg", "setl",
];
const WRITES_MORE: [&str; 2] = ["seta", "setb"];

/// A value the walk tracks in a register or on the stack. The tuples the
/// report prints are the same shapes (`repr`).
#[derive(Clone, PartialEq, Debug)]
pub enum V {
    Init,
    Unk,
    /// The unpacked argument cells.
    P,
    /// A stack slot that is not an argument.
    Slot,
    /// A leaf's answer, with its width when read through `al`/`ax`.
    Res(Option<u8>),
    /// A cell: byte offset, width, sign-extended.
    Arg { off: i64, w: u8, signed: bool },
    Const(i64),
    Global { off: i64, w: u8 },
    Field(Box<V>, i64, u8),
}

impl V {
    pub fn tag(&self) -> &'static str {
        match self {
            V::Init => "init",
            V::Unk => "unk",
            V::P => "p",
            V::Slot => "slot",
            V::Res(_) => "res",
            V::Arg { .. } => "arg",
            V::Const(_) => "const",
            V::Global { .. } => "global",
            V::Field(..) => "field",
        }
    }

    /// How Python printed the tuple.
    pub fn repr(&self) -> String {
        match self {
            V::Res(None) => "('res',)".to_string(),
            V::Res(Some(w)) => format!("('res', {w})"),
            V::Arg { off, w, signed } => format!("('arg', {off}, {w}, {})", if *signed { "True" } else { "False" }),
            V::Const(n) => format!("('const', {n})"),
            V::Global { off, w } => format!("('global', {off}, {w})"),
            V::Field(b, off, w) => format!("('field', {}, {off}, {w})", b.repr()),
            v => format!("('{}',)", v.tag()),
        }
    }
}

pub fn repr_opt(v: &Option<V>) -> String {
    v.as_ref().map_or("None".to_string(), V::repr)
}

pub enum Shape {
    Leaf,
    Store,
    Other,
}

/// One call to something other than the unpack and the answer.
pub struct Call {
    pub to: i64,
    /// The stack words pushed, first push first.
    pub stack: Vec<V>,
    /// The register inputs, in `CALL_ORDER`.
    pub regs: Vec<(String, V)>,
    pub site: i64,
}

pub struct Analysis {
    pub shape: Shape,
    pub why: String,
    pub calls: Vec<Call>,
    pub stores: usize,
    pub answer: Option<V>,
    /// The marshal code starts here: after the unpack, else at the entry.
    pub start: i64,
}

impl Analysis {
    fn other(why: String) -> Self {
        Analysis { shape: Shape::Other, why, calls: Vec::new(), stores: 0, answer: None, start: 0 }
    }
}

// ------------------------------------------------------------------ the disassembler

/// `h2 disasm XBE 0xADDR N` lines: (address, instruction text).
pub fn disasm(xbe: &str, addr: i64, n: usize) -> Result<Vec<(i64, String)>> {
    let o = Command::new("h2")
        .args(["disasm", xbe, &format!("{addr:#x}"), &n.to_string()])
        .output()
        .context("could not run `h2 disasm` (is `h2` on PATH?)")?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut lines = Vec::new();
    for line in out.lines() {
        let b = line.as_bytes();
        if !line.starts_with("0x") {
            continue;
        }
        let mut p = 2;
        let hex = |p: &mut usize| {
            let s = *p;
            while *p < b.len() && b[*p].is_ascii_hexdigit() && !b[*p].is_ascii_uppercase() {
                *p += 1;
            }
            s..*p
        };
        let a = hex(&mut p);
        let ws = |p: &mut usize| {
            let s = *p;
            while *p < b.len() && is_space(b[*p]) {
                *p += 1;
            }
            *p > s
        };
        if a.is_empty() || !ws(&mut p) {
            continue;
        }
        let bytes = hex(&mut p);
        if bytes.is_empty() || !ws(&mut p) {
            continue;
        }
        let Ok(addr) = i64::from_str_radix(&line[a], 16) else { continue };
        lines.push((addr, line[p..].trim().to_string()));
    }
    Ok(lines)
}

// ------------------------------------------------------------------ operands

/// A number as the disassembler and the walk write it: `0x..`, `..h` or decimal.
pub fn num(s: &str) -> Result<i64> {
    let s = s.trim();
    let l = s.to_ascii_lowercase();
    let r = if l.ends_with('h') {
        i64::from_str_radix(&l[..l.len() - 1].replace('_', ""), 16)
    } else if let Some(h) = l.strip_prefix("0x") {
        i64::from_str_radix(&h.replace('_', ""), 16)
    } else {
        l.replace('_', "").parse::<i64>()
    };
    r.map_err(|_| anyhow!("not a number: {s:?}"))
}

/// `^-?[0-9a-f]+h?$`, case-insensitive (`-` only when `neg`).
fn looks_num(s: &str, neg: bool) -> bool {
    let s = if neg { s.strip_prefix('-').unwrap_or(s) } else { s };
    let s = s.strip_suffix(['h', 'H']).unwrap_or(s);
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn is_reg32(r: &str) -> bool {
    REGS32.contains(&r)
}

fn sub_full(r: &str) -> Option<&'static str> {
    match r {
        "al" | "ax" => Some("eax"),
        "cl" | "cx" => Some("ecx"),
        "dl" | "dx" => Some("edx"),
        "bl" | "bx" => Some("ebx"),
        "si" => Some("esi"),
        "di" => Some("edi"),
        _ => None,
    }
}

fn sub_width(r: &str) -> Option<u8> {
    match r {
        "al" | "cl" | "dl" | "bl" => Some(1),
        "ax" | "cx" | "dx" | "bx" | "si" | "di" => Some(2),
        _ => None,
    }
}

/// `SUB.get(r, r)`: a sub-register's 32-bit register, else itself.
fn canon(r: &str) -> String {
    sub_full(r).unwrap_or(r).to_string()
}

fn is_reg_or_sub(r: &str) -> bool {
    is_reg32(r) || sub_full(r).is_some()
}

/// A leaf's answer read through `al`/`ax` keeps its width.
fn narrow(v: V, s: &str) -> V {
    if v == V::Res(None) && sub_full(s).is_some() {
        return V::Res(Some(if s.ends_with('l') { 1 } else { 2 }));
    }
    v
}

pub struct Mem {
    pub w: Option<u8>,
    pub base: Option<String>,
    pub off: i64,
}

/// `[reg+off]` or `[abs]`.
fn parse_mem(s: &str) -> Result<Option<Mem>> {
    let s = s.trim();
    let (w, rest) = if let Some(r) = s.strip_prefix("byte ptr ") {
        (Some(1), r)
    } else if let Some(r) = s.strip_prefix("word ptr ") {
        (Some(2), r)
    } else if let Some(r) = s.strip_prefix("dword ptr ") {
        (Some(4), r)
    } else {
        (None, s)
    };
    let Some(body) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else { return Ok(None) };
    if body.contains('*') {
        return Ok(None);
    }
    let b = body.as_bytes();
    let (mut base, mut off) = (None, 0i64);
    let mut i = 0;
    while i < b.len() {
        let sign_char = b[i] == b'+' || b[i] == b'-';
        let start = if sign_char { i + 1 } else { i };
        if start >= b.len() || !b[start].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut end = start;
        while end < b.len() && b[end].is_ascii_alphanumeric() {
            end += 1;
        }
        let sign = if sign_char && b[i] == b'-' { -1 } else { 1 };
        let t = &body[start..end];
        if is_reg32(t) || t == "esp" {
            base = Some(t.to_string());
        } else {
            off += sign * num(t)?;
        }
        i = end;
    }
    Ok(Some(Mem { w, base, off }))
}

/// The operands, split on commas outside brackets.
fn split_ops(rest: &str) -> Vec<String> {
    if rest.is_empty() {
        return Vec::new();
    }
    let b = rest.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    for i in 0..b.len() {
        if b[i] != b',' {
            continue;
        }
        // A comma followed by `]` before any `[` is inside brackets.
        let inside = b[i + 1..].iter().find(|&&c| c == b'[' || c == b']') == Some(&b']');
        if !inside {
            out.push(rest[start..i].trim().to_string());
            start = i + 1;
        }
    }
    out.push(rest[start..].trim().to_string());
    out
}

fn split_insn(text: &str) -> (&str, Vec<String>) {
    match text.split_once(' ') {
        Some((mn, rest)) => (mn, split_ops(rest)),
        None => (text, Vec::new()),
    }
}

/// The text after the first `[`, which keys a stack slot.
fn after_bracket(s: &str) -> String {
    s.split_once('[').map_or(String::new(), |(_, r)| r.to_string())
}

fn rg(regs: &HashMap<String, V>, r: &str) -> Result<V> {
    regs.get(r).cloned().ok_or_else(|| anyhow!("no register {r}"))
}

// -------------------------------------------------------------- the analysis

/// Walks an evaluator linearly: the unpack, the loads, the calls, the answer.
pub fn analyse(lines: &[(i64, String)]) -> Result<Analysis> {
    let mut regs: HashMap<String, V> = HashMap::new();
    for r in REGS32.iter().chain(XMM.iter()) {
        regs.insert(r.to_string(), V::Init);
    }
    let mut stack: Vec<V> = Vec::new();
    let mut slots: HashMap<(usize, String), V> = HashMap::new();
    let mut calls: Vec<Call> = Vec::new();
    let mut stores = 0usize;
    let mut answer: Option<V> = None;
    let mut dirty: HashSet<String> = HashSet::new();
    let mut prev = String::new();
    // The marshal code: after the unpack, else the entry.
    let mut start = lines.first().map_or(0, |l| l.0);
    let mut take_start = false;
    for (addr, text) in lines {
        let addr = *addr;
        if take_start {
            start = addr;
            take_start = false;
        }
        let (mn, ops) = split_insn(text);
        let other = |why: &str| Ok(Analysis::other(format!("{addr:#x} {text}: {why}")));
        match mn {
            "int3" | "ret" => break,
            "push" => {
                let v = ops.first().ok_or_else(|| anyhow!("push without an operand: {text}"))?.clone();
                dirty.remove(&v); // a pushed register is a stack argument, not a register input
                if is_reg32(&v) {
                    let cur = rg(&regs, &v)?;
                    stack.push(if cur == V::Init { V::Slot } else { cur });
                } else if looks_num(&v, false) {
                    stack.push(V::Const(num(&v)?));
                } else {
                    return other("push operand");
                }
                prev = mn.to_string();
                continue;
            }
            "pop" => {
                stack.pop();
                let r = ops.first().ok_or_else(|| anyhow!("pop without an operand: {text}"))?;
                regs.insert(r.clone(), V::Unk);
                continue;
            }
            "call" => {
                let target = num(ops.first().ok_or_else(|| anyhow!("call without a target: {text}"))?)?;
                if target == UNPACK {
                    take_start = true;
                    let keep = stack.len().saturating_sub(4);
                    stack.truncate(keep);
                    regs.insert("eax".to_string(), V::P);
                } else if target == ANSWER {
                    answer = Some(rg(&regs, "eax")?);
                } else {
                    let args: Vec<V> = stack.iter().filter(|v| **v != V::Slot).cloned().collect();
                    let mut inputs = Vec::new();
                    for r in CALL_ORDER {
                        if dirty.contains(r) {
                            let v = rg(&regs, r)?;
                            if matches!(v, V::Arg { .. } | V::Const(_)) {
                                inputs.push((r.to_string(), v));
                            }
                        }
                    }
                    calls.push(Call { to: target, stack: args, regs: inputs, site: addr });
                    regs.insert("eax".to_string(), V::Res(None));
                    regs.insert("ecx".to_string(), V::Unk);
                    regs.insert("edx".to_string(), V::Unk);
                    stack.retain(|v| *v == V::Slot);
                }
                continue;
            }
            "test" | "cmp" => {
                prev = text.clone();
                continue;
            }
            "je" | "jne" | "jz" | "jnz" => {
                if prev.starts_with("test eax,eax") || prev.starts_with("test eax, eax") {
                    continue;
                }
                return other("branch");
            }
            "movss" | "movd" if ops.len() == 2 && ops[0].starts_with("xmm") && ops[1].contains('[') => {
                // A real argument loaded into an SSE register the leaf takes it in.
                let mem = parse_mem(&ops[1])?;
                let Some(m) = mem else { return other("xmm source") };
                let Some(base) = &m.base else { return other("xmm source") };
                if rg(&regs, base)? != V::P {
                    return other("xmm source");
                }
                regs.insert(ops[0].clone(), V::Arg { off: m.off, w: 4, signed: false });
                dirty.insert(ops[0].clone());
                prev = mn.to_string();
                continue;
            }
            "movsx" | "movzx" | "mov" => {
                if ops.len() != 2 {
                    return other("operands");
                }
                let (d, s) = (ops[0].as_str(), ops[1].as_str());
                let dreg = canon(d);
                let dw = sub_width(d);
                if is_reg_or_sub(d) {
                    dirty.insert(dreg.clone());
                    let mem = if s.contains('[') { parse_mem(s)? } else { None };
                    if s.contains('[') && mem.is_none() {
                        regs.insert(dreg, V::Unk); // the descriptor lookup `[eax*4+table]`
                    } else if let Some(m) = mem {
                        let width = m.w.or(dw).unwrap_or(4);
                        let v = match m.base.as_deref() {
                            Some("esp") => {
                                // A stack slot: the prologue's (unk) or a spilled answer.
                                let key = (stack.len(), after_bracket(s));
                                slots.get(&key).cloned().unwrap_or(V::Unk)
                            }
                            Some(base) => {
                                let cur = rg(&regs, base)?;
                                if cur == V::P {
                                    V::Arg { off: m.off, w: width, signed: mn == "movsx" }
                                } else {
                                    V::Field(Box::new(cur), m.off, width)
                                }
                            }
                            None => V::Global { off: m.off, w: width },
                        };
                        regs.insert(dreg, v);
                    } else if is_reg_or_sub(s) {
                        let v = narrow(rg(&regs, &canon(s))?, s);
                        regs.insert(dreg, v);
                    } else if looks_num(s, true) {
                        let n = match s.strip_prefix('-') {
                            Some(r) => -num(r)?,
                            None => num(s)?,
                        };
                        regs.insert(dreg, V::Const(n));
                    } else {
                        return other("mov source");
                    }
                    continue;
                }
                // A store.
                let Some(m) = parse_mem(d)? else { return other("store target") };
                let src = if is_reg_or_sub(s) { narrow(rg(&regs, &canon(s))?, s) } else { V::Const(num(s)?) };
                if m.base.as_deref() == Some("esp") {
                    let key = (stack.len(), after_bracket(d));
                    slots.insert(key.clone(), if src != V::Init { src.clone() } else { V::Unk });
                    if matches!(s, "al" | "ax" | "cl") {
                        slots.insert(key, src);
                    }
                    continue;
                }
                if let Some(b) = &m.base {
                    rg(&regs, b)?;
                }
                stores += 1;
                continue;
            }
            "xor" if ops.len() == 2 && ops[0] == ops[1] => {
                let r = canon(&ops[0]);
                regs.insert(r.clone(), V::Const(0));
                dirty.insert(r);
                continue;
            }
            "lea" => {
                let r = ops.first().ok_or_else(|| anyhow!("lea without an operand: {text}"))?;
                regs.insert(r.clone(), V::Unk);
                continue;
            }
            "or" if ops.len() == 2 && ops[1].to_lowercase() == "0ffffffffh" => {
                let r = canon(&ops[0]);
                regs.insert(r.clone(), V::Const(0xFFFF_FFFF));
                dirty.insert(r);
                continue;
            }
            _ => return other(&format!("mnemonic {mn}")),
        }
    }
    let nleaf = calls.len();
    let shape = if nleaf == 1 && stores == 0 {
        Shape::Leaf
    } else if nleaf == 0 && stores > 0 {
        Shape::Store
    } else {
        return Ok(Analysis::other(format!("{nleaf} calls, {stores} stores")));
    };
    Ok(Analysis { shape, why: String::new(), calls, stores, answer, start })
}

// ---------------------------------------------------------------- guest calls

fn full_of(t: &str) -> &str {
    match t {
        "al" | "ah" | "ax" => "eax",
        "cl" | "ch" | "cx" => "ecx",
        "dl" | "dh" | "dx" => "edx",
        "bl" | "bh" | "bx" => "ebx",
        "si" => "esi",
        "di" => "edi",
        t => t,
    }
}

/// The registers an operand names (`reg_names`): whole words of two or three
/// lowercase letters or `xmmN`, mapped to their full register.
fn reg_names(op: &str) -> Vec<String> {
    let b = op.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !is_word(b[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && is_word(b[j]) {
            j += 1;
        }
        let w = &op[i..j];
        let plain = (2..=3).contains(&w.len()) && w.bytes().all(|c| c.is_ascii_lowercase());
        let xmm = w.len() == 4 && w.starts_with("xmm") && w.as_bytes()[3].is_ascii_digit();
        if plain || xmm {
            let f = full_of(w);
            if REGS32.contains(&f) || XMM.contains(&f) || f == "ebp" {
                out.push(f.to_string());
            }
        }
        i = j;
    }
    out
}

/// The registers the leaf reads before it writes them, over its fallthrough
/// path (past conditional branches and calls, which clobber `eax`, `ecx`,
/// `edx` and the xmm registers, up to the first `jmp` or `ret`). A push of a
/// callee-saved register is a save, not a read.
fn live_in(xbe: &str, entry: i64, n: usize) -> Result<HashSet<String>> {
    let mut read: HashSet<String> = HashSet::new();
    let mut written: HashSet<String> = HashSet::new();
    for (i, (_addr, text)) in disasm(xbe, entry, n)?.iter().enumerate() {
        let (mn, ops) = split_insn(text);
        if matches!(mn, "ret" | "jmp" | "int3") {
            break;
        }
        if mn.starts_with('j') {
            continue; // a conditional branch: the fallthrough path goes on
        }
        if mn == "call" {
            for r in ["eax", "ecx", "edx"].iter().chain(XMM.iter()) {
                written.insert(r.to_string());
            }
            continue;
        }
        if mn == "push" && !ops.is_empty() && (SAVED.contains(&ops[0].as_str()) || (i == 0 && ops[0] == "ecx")) {
            continue; // a save, or the first `push ecx` that makes a local's slot
        }
        if mn == "lea" && ops.len() == 2 && ops[1].replace("+0]", "]") == format!("[{}]", ops[0]) {
            continue; // `lea r,[r]`: alignment padding
        }
        let zeroing = matches!(mn, "xor" | "sub" | "xorps" | "pxor");
        let in_writes = WRITES.contains(&mn) || WRITES_MORE.contains(&mn);
        let srcs: Vec<String>;
        let dsts: Vec<String>;
        if mn == "or" && ops.len() == 2 && ops[1].to_lowercase() == "0ffffffffh" && !ops[0].contains('[') {
            dsts = ops[..1].to_vec(); // `or r, -1` sets r
            srcs = Vec::new();
        } else if !ops.is_empty() && !ops[0].contains('[') && (in_writes || (zeroing && ops.len() == 2 && ops[0] == ops[1])) {
            dsts = ops[..1].to_vec();
            srcs = if zeroing { Vec::new() } else { ops[1..].to_vec() };
        } else {
            srcs = ops.clone();
            dsts = Vec::new();
        }
        for o in &srcs {
            for r in reg_names(o) {
                if !written.contains(&r) {
                    read.insert(r);
                }
            }
        }
        for o in &dsts {
            for r in reg_names(o) {
                written.insert(r);
            }
        }
    }
    read.remove("ebp");
    Ok(read)
}

fn is_input(v: &V) -> bool {
    match v {
        V::Const(_) => true,
        V::Arg { off, w, .. } => off % 4 == 0 && *off >= 0 && matches!(w, 1 | 2 | 4),
        _ => false,
    }
}

/// None when the evaluator is a guest call to emit, else why not.
pub fn guest_check(call: &Call, ret: &str, ps: &[String], answer: &Option<V>, xbe: &str) -> Result<Option<String>> {
    for v in &call.stack {
        if !is_input(v) {
            return Ok(Some(format!("a stack word from {}", v.repr())));
        }
    }
    for (r, v) in &call.regs {
        if !is_input(v) {
            return Ok(Some(format!("{r} from {}", v.repr())));
        }
    }
    for v in call.stack.iter().chain(call.regs.iter().map(|(_, v)| v)) {
        if let V::Arg { off, .. } = v
            && off.div_euclid(4) >= ps.len() as i64
        {
            return Ok(Some(format!("cell {} past the {} parameters", off.div_euclid(4), ps.len())));
        }
    }
    if ret == "void" {
        if *answer != Some(V::Const(0)) {
            return Ok(Some(format!("a void answer of {}", repr_opt(answer))));
        }
    } else if answer.as_ref().map(V::tag) != Some("res") {
        return Ok(Some(format!("the answer {} is not the leaf's", repr_opt(answer))));
    }
    if ret == "real" {
        return Ok(Some("a real answer (xmm0 or st0)".to_string()));
    }
    let have: HashSet<&str> = call.regs.iter().map(|(r, _)| r.as_str()).collect();
    let mut unset: Vec<String> = live_in(xbe, call.to, 64)?.into_iter().filter(|r| !have.contains(r.as_str())).collect();
    unset.sort();
    if !unset.is_empty() {
        return Ok(Some(format!("the leaf reads {} the evaluator does not load from a cell", unset.join(", "))));
    }
    Ok(None)
}
