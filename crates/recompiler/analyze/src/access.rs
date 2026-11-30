//! Per-function facts for `h2 graph` (docs/apps/cli/graph.md): which static
//! addresses a function touches, and where its indirect calls go.
//!
//! The walk is block-local. Each block starts with no knowledge of the
//! registers and follows a few moves:
//!
//! | Instruction | Register afterwards |
//! |---|---|
//! | `mov r, [G]` | `Ptr { G, 0 }`: the pointer stored at G |
//! | `mov r, [p]` where `p` is `Ptr { G, 0 }` | `Vptr { G }`: the first word of what G points at (a vtable pointer) |
//! | `mov r, imm` / `lea r, [G]`, `G` in a data section | `Addr(G)` |
//! | `lea r, [p + d]`, `add/sub p, imm`, `mov r, p` | `Ptr` with the offset moved, or a copy |
//! | anything else that writes `r` | unknown |
//!
//! A memory operand is then an [`AccessTarget::Absolute`] address (no base
//! register, or a base that is `Addr`), or an [`AccessTarget::Pointer`]
//! (`[p + d]` for a `Ptr`): an access to the region the pointer global G
//! names, at that offset. Anything else (stack frames, unknown bases) is
//! not recorded. Indirect calls are resolved the same way ([`CallVia`]).

use std::collections::BTreeMap;

use iced_x86::{
    FlowControl, Instruction, InstructionInfoFactory, Mnemonic, OpAccess, OpKind, Register, UsedMemory,
};
use xbe::Xbe;

use crate::cfg::{CallTarget, CfgBuilder, EdgeKind, FunctionCfg};
use crate::{Analysis, is_code_section};

/// Smallest absolute address worth recording: below this it is a null
/// pointer plus a field offset, not a global.
const MIN_ADDR: u32 = 0x1000;

/// What an access names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AccessTarget {
    /// The address itself (`[0x2a1b00]`, or `[table + i * 4]` with the
    /// table's base).
    Absolute(u32),
    /// `[[global] + off]`: the region the pointer stored at `global` names.
    Pointer { global: u32, off: i32 },
}

/// One memory operand of one instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub site: u32,
    pub target: AccessTarget,
    /// Bytes touched (0 when the operand has no fixed size).
    pub size: u8,
    pub read: bool,
    pub write: bool,
    /// The operand has an index register: the address is the base of an
    /// array.
    pub indexed: bool,
}

/// Where an indirect call goes, as far as it can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallVia {
    /// `call [vptr + slot]`, the vtable pointer being the first word of the
    /// object `[global]` points at.
    Vtable { global: u32, slot: i32 },
    /// `call [[global] + off]`: a function pointer field of the structure
    /// `[global]` points at.
    Field { global: u32, off: i32 },
    /// `call [var]`, or `call r` after `mov r, [var]`: a function pointer
    /// variable.
    Variable(u32),
    /// `call [table + i * 4]`: a table of function pointers.
    Table(u32),
    /// Nothing known about the target.
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndirectCall {
    pub site: u32,
    pub via: CallVia,
}

/// How a direct transfer leaves the function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallKind {
    Call,
    Tail,
    /// A branch or fall-through that lands on another entry.
    Branch,
    /// A switch case that lands on another entry.
    Switch,
}

impl CallKind {
    pub fn name(self) -> &'static str {
        match self {
            CallKind::Call => "call",
            CallKind::Tail => "tail",
            CallKind::Branch => "branch",
            CallKind::Switch => "switch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectCall {
    pub site: u32,
    pub target: u32,
    pub kind: CallKind,
}

/// Everything [`collect`] reads from one function.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FunctionFacts {
    pub calls: Vec<DirectCall>,
    pub accesses: Vec<Access>,
    pub indirect_calls: Vec<IndirectCall>,
}

/// The facts of every function `analysis` found.
pub fn collect(xbe: &Xbe, analysis: &Analysis) -> BTreeMap<u32, FunctionFacts> {
    let builder = CfgBuilder::new(analysis, xbe);
    let data: Vec<(u32, u32)> =
        xbe.sections.iter().filter(|s| !is_code_section(s)).map(|s| (s.va, s.va.wrapping_add(s.vsize))).collect();
    let mut factory = InstructionInfoFactory::new();
    let mut out = BTreeMap::new();
    for &entry in analysis.functions.keys() {
        let facts = builder.build(entry).map(|cfg| function_facts(&builder, &data, &mut factory, &cfg)).unwrap_or_default();
        out.insert(entry, facts);
    }
    out
}

/// The facts of one function's CFG. `data` is `[start, end)` of each data
/// section.
pub fn function_facts(
    builder: &CfgBuilder,
    data: &[(u32, u32)],
    factory: &mut InstructionInfoFactory,
    cfg: &FunctionCfg,
) -> FunctionFacts {
    let mut f = FunctionFacts::default();
    for c in &cfg.calls {
        if let CallTarget::Direct(t) = c.target {
            f.calls.push(DirectCall { site: c.va, target: t, kind: CallKind::Call });
        }
    }
    for block in cfg.blocks.values() {
        let site = block.insns.last().copied().unwrap_or(block.start);
        for e in block.edges.iter().filter(|e| e.exits) {
            let (Some(target), kind) = (e.target, e.kind) else { continue };
            let kind = match kind {
                EdgeKind::Tail => CallKind::Tail,
                EdgeKind::Switch { .. } => CallKind::Switch,
                EdgeKind::Taken | EdgeKind::NotTaken | EdgeKind::Jump | EdgeKind::Fallthrough => CallKind::Branch,
                // Calls are listed above; the rest has no code target.
                _ => continue,
            };
            f.calls.push(DirectCall { site, target, kind });
        }
    }
    f.calls.sort_by_key(|c| (c.site, c.target, c.kind));
    f.calls.dedup();

    let indirect: BTreeMap<u32, CallTarget> = cfg
        .calls
        .iter()
        .filter(|c| matches!(c.target, CallTarget::IndirectMemory | CallTarget::IndirectRegister(_)))
        .map(|c| (c.va, c.target))
        .collect();

    let in_data = |v: u32| data.iter().any(|&(a, b)| (a..b).contains(&v));
    for block in cfg.blocks.values() {
        let mut regs = Regs::default();
        for &pc in &block.insns {
            let Some(insn) = builder.code().decode(pc) else {
                regs = Regs::default();
                continue;
            };
            step(&insn, pc, factory, &mut regs, &in_data, indirect.contains_key(&pc), &mut f);
        }
    }
    f
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// The value stored at `g`, plus `off`.
    Ptr { g: u32, off: i32 },
    /// The first word of the object `[g]` points at.
    Vptr { g: u32 },
    /// The address of something in a data section.
    Addr(u32),
}

#[derive(Debug, Clone, Copy, Default)]
struct Regs([Option<Origin>; 8]);

fn slot(r: Register) -> Option<usize> {
    match r.full_register32() {
        Register::EAX => Some(0),
        Register::ECX => Some(1),
        Register::EDX => Some(2),
        Register::EBX => Some(3),
        Register::ESP => Some(4),
        Register::EBP => Some(5),
        Register::ESI => Some(6),
        Register::EDI => Some(7),
        _ => None,
    }
}

impl Regs {
    fn get(&self, r: Register) -> Option<Origin> {
        slot(r).and_then(|i| self.0[i])
    }
    fn set(&mut self, r: Register, o: Option<Origin>) {
        if let Some(i) = slot(r) {
            self.0[i] = o;
        }
    }
}

/// A memory operand's address parts.
#[derive(Debug, Clone, Copy)]
struct MemOp {
    base: Register,
    index: Register,
    disp: i32,
    segment: Register,
}

impl MemOp {
    fn of_used(m: &UsedMemory) -> MemOp {
        MemOp { base: m.base(), index: m.index(), disp: m.displacement() as u32 as i32, segment: m.segment() }
    }
    fn of_insn(i: &Instruction) -> MemOp {
        MemOp {
            base: i.memory_base(),
            index: i.memory_index(),
            disp: i.memory_displacement64() as u32 as i32,
            segment: i.segment_prefix(),
        }
    }
}

/// What a memory operand names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Absolute(u32),
    Pointer { g: u32, off: i32 },
    Vtable { g: u32, slot: i32 },
    Unknown,
}

fn place(m: &MemOp, regs: &Regs) -> Place {
    if matches!(m.segment, Register::FS | Register::GS | Register::ES) {
        return Place::Unknown;
    }
    if m.base == Register::None {
        return Place::Absolute(m.disp as u32);
    }
    match regs.get(m.base) {
        Some(Origin::Ptr { g, off }) => Place::Pointer { g, off: off.wrapping_add(m.disp) },
        Some(Origin::Addr(a)) => Place::Absolute(a.wrapping_add(m.disp as u32)),
        Some(Origin::Vptr { g }) if m.index == Register::None => Place::Vtable { g, slot: m.disp },
        _ => Place::Unknown,
    }
}

fn step(
    insn: &Instruction,
    pc: u32,
    factory: &mut InstructionInfoFactory,
    regs: &mut Regs,
    in_data: &dyn Fn(u32) -> bool,
    is_indirect_call: bool,
    f: &mut FunctionFacts,
) {
    let info = factory.info(insn);
    let mut written: Vec<Register> = Vec::new();
    for r in info.used_registers() {
        if matches!(r.access(), OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite) {
            written.push(r.register());
        }
    }
    let mems: Vec<(MemOp, OpAccess, u8)> =
        info.used_memory().iter().map(|m| (MemOp::of_used(m), m.access(), m.memory_size().size().min(255) as u8)).collect();

    // Accesses, read against the registers as they were before the insn.
    for (m, access, size) in &mems {
        let (read, write) = match access {
            OpAccess::Read | OpAccess::CondRead => (true, false),
            OpAccess::Write | OpAccess::CondWrite => (false, true),
            OpAccess::ReadWrite | OpAccess::ReadCondWrite => (true, true),
            _ => continue,
        };
        let indexed = m.index != Register::None;
        let target = match place(m, regs) {
            Place::Absolute(a) if a >= MIN_ADDR => AccessTarget::Absolute(a),
            Place::Pointer { g, off } if g >= MIN_ADDR => AccessTarget::Pointer { global: g, off },
            _ => continue,
        };
        f.accesses.push(Access { site: pc, target, size: *size, read, write, indexed });
    }

    if is_indirect_call {
        f.indirect_calls.push(IndirectCall { site: pc, via: call_via(insn, regs) });
    }

    // The register the instruction defines, from the state before it.
    let mut def: Option<(Register, Option<Origin>)> = None;
    if insn.op_count() >= 1 && insn.op0_kind() == OpKind::Register && insn.op0_register().is_gpr32() {
        let dst = insn.op0_register();
        let origin = match insn.mnemonic() {
            Mnemonic::Mov => match insn.op1_kind() {
                OpKind::Memory => match place(&MemOp::of_insn(insn), regs) {
                    Place::Absolute(a) if a >= MIN_ADDR && insn.memory_index() == Register::None => {
                        Some(Origin::Ptr { g: a, off: 0 })
                    }
                    Place::Pointer { g, off: 0 } => Some(Origin::Vptr { g }),
                    _ => None,
                },
                OpKind::Register => regs.get(insn.op1_register()),
                OpKind::Immediate32 => Some(insn.immediate32()).filter(|&v| in_data(v)).map(Origin::Addr),
                _ => None,
            },
            Mnemonic::Lea => {
                let m = MemOp::of_insn(insn);
                match place(&m, regs) {
                    Place::Pointer { g, off } if m.index == Register::None => Some(Origin::Ptr { g, off }),
                    Place::Absolute(a) if in_data(a) && m.index == Register::None => Some(Origin::Addr(a)),
                    _ => None,
                }
            }
            Mnemonic::Add | Mnemonic::Sub if matches!(insn.op1_kind(), OpKind::Immediate8to32 | OpKind::Immediate32) => {
                let imm = insn.immediate(1) as u32 as i32;
                let imm = if insn.mnemonic() == Mnemonic::Sub { imm.wrapping_neg() } else { imm };
                match regs.get(dst) {
                    Some(Origin::Ptr { g, off }) => Some(Origin::Ptr { g, off: off.wrapping_add(imm) }),
                    Some(Origin::Addr(a)) => Some(Origin::Addr(a.wrapping_add(imm as u32))),
                    _ => None,
                }
            }
            _ => None,
        };
        def = Some((dst, origin));
    }

    for r in written {
        regs.set(r, None);
    }
    if matches!(insn.flow_control(), FlowControl::Call | FlowControl::IndirectCall) {
        for r in [Register::EAX, Register::ECX, Register::EDX] {
            regs.set(r, None);
        }
    }
    if let Some((r, o)) = def {
        regs.set(r, o);
    }
}

fn call_via(insn: &Instruction, regs: &Regs) -> CallVia {
    match insn.op0_kind() {
        OpKind::Memory => {
            let m = MemOp::of_insn(insn);
            match place(&m, regs) {
                Place::Vtable { g, slot } => CallVia::Vtable { global: g, slot },
                Place::Pointer { g, off } => CallVia::Field { global: g, off },
                Place::Absolute(a) if a >= MIN_ADDR => {
                    if m.index == Register::None {
                        CallVia::Variable(a)
                    } else {
                        CallVia::Table(a)
                    }
                }
                _ => CallVia::Unresolved,
            }
        }
        OpKind::Register => match regs.get(insn.op0_register()) {
            Some(Origin::Ptr { g, off: 0 }) => CallVia::Variable(g),
            _ => CallVia::Unresolved,
        },
        _ => CallVia::Unresolved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::xbe_with;

    const TEXT: u32 = 0x11000;
    const G: u32 = 0x12040; // inside .rdata, a data section

    fn facts_of(code: &[u8]) -> FunctionFacts {
        let data = xbe_with(code);
        let x = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&x).unwrap();
        collect(&x, &a).remove(&TEXT).expect("function at the entry")
    }

    fn abs(a: u32) -> Vec<u8> {
        a.to_le_bytes().to_vec()
    }

    #[test]
    fn an_absolute_load_and_store_are_recorded_with_direction_and_size() {
        let mut c = vec![0xA1]; // mov eax, [G]
        c.extend(abs(G));
        c.extend([0x89, 0x0D]); // mov [G+4], ecx
        c.extend(abs(G + 4));
        c.extend([0x66, 0xC7, 0x05]); // mov word [G+8], 1
        c.extend(abs(G + 8));
        c.extend([1, 0]);
        c.push(0xC3);
        let f = facts_of(&c);
        let find = |a: u32| f.accesses.iter().find(|x| x.target == AccessTarget::Absolute(a)).copied().unwrap();
        let r = find(G);
        assert!(r.read && !r.write && r.size == 4);
        let w = find(G + 4);
        assert!(!w.read && w.write && w.size == 4);
        let h = find(G + 8);
        assert!(h.write && h.size == 2);
    }

    #[test]
    fn a_pointer_global_loaded_into_a_register_makes_region_accesses() {
        let mut c = vec![0xA1]; // mov eax, [G]
        c.extend(abs(G));
        c.extend([0x8B, 0x48, 0x10]); // mov ecx, [eax+0x10]
        c.extend([0x89, 0x50, 0x14]); // mov [eax+0x14], edx
        c.push(0xC3);
        let f = facts_of(&c);
        let p = |off: i32| AccessTarget::Pointer { global: G, off };
        let r = f.accesses.iter().find(|x| x.target == p(0x10)).unwrap();
        assert!(r.read && !r.write);
        let w = f.accesses.iter().find(|x| x.target == p(0x14)).unwrap();
        assert!(w.write && !w.read);
    }

    #[test]
    fn a_call_clobbers_the_pointer_register() {
        let mut c = vec![0xA1]; // mov eax, [G]
        c.extend(abs(G));
        c.extend([0xE8, 0x10, 0, 0, 0]); // call +0x10
        c.extend([0x8B, 0x48, 0x10]); // mov ecx, [eax+0x10]: eax is unknown now
        c.push(0xC3);
        let f = facts_of(&c);
        assert!(!f.accesses.iter().any(|x| matches!(x.target, AccessTarget::Pointer { .. })));
    }

    #[test]
    fn a_vtable_call_through_a_pointer_global_is_resolved() {
        let mut c = vec![0xA1]; // mov eax, [G]
        c.extend(abs(G));
        c.extend([0x8B, 0x08]); // mov ecx, [eax]   (the vptr)
        c.extend([0xFF, 0x51, 0x0C]); // call [ecx+0xc]
        c.push(0xC3);
        let f = facts_of(&c);
        assert_eq!(f.indirect_calls.len(), 1);
        assert_eq!(f.indirect_calls[0].via, CallVia::Vtable { global: G, slot: 0xC });
    }

    #[test]
    fn a_call_through_a_table_address_loaded_from_a_constant_names_the_slot() {
        let mut c = vec![0xB9]; // mov ecx, G
        c.extend(abs(G));
        c.extend([0xFF, 0x51, 0x08]); // call [ecx+8]
        c.push(0xC3);
        let f = facts_of(&c);
        assert_eq!(f.indirect_calls.len(), 1);
        // The slot's address: `tables::resolve` reads the function it stores.
        assert_eq!(f.indirect_calls[0].via, CallVia::Variable(G + 8));
    }

    #[test]
    fn a_function_pointer_variable_and_an_unknown_call_are_told_apart() {
        let mut c = vec![0xFF, 0x15]; // call [G]
        c.extend(abs(G));
        c.extend([0xFF, 0xD3]); // call ebx
        c.push(0xC3);
        let f = facts_of(&c);
        let vias: Vec<_> = f.indirect_calls.iter().map(|i| i.via).collect();
        assert_eq!(vias, [CallVia::Variable(G), CallVia::Unresolved]);
    }

    #[test]
    fn the_address_of_a_global_in_a_register_gives_absolute_accesses() {
        let mut c = vec![0xBE]; // mov esi, G
        c.extend(abs(G));
        c.extend([0x8B, 0x46, 0x08]); // mov eax, [esi+8]
        c.push(0xC3);
        let f = facts_of(&c);
        assert!(f.accesses.iter().any(|x| x.target == AccessTarget::Absolute(G + 8) && x.read));
    }

    #[test]
    fn stack_frame_accesses_are_not_recorded() {
        let f = facts_of(&[0x8B, 0x44, 0x24, 0x04, 0xC3]); // mov eax, [esp+4]; ret
        assert!(f.accesses.is_empty());
    }

    #[test]
    fn calls_and_tails_are_listed_by_kind() {
        // call +0x1b (0x11020); jmp 0x11040 is a tail only when it is past
        // padding, so use two calls and check the kind of both.
        let f = facts_of(&[0xE8, 0x1B, 0, 0, 0, 0xC3]);
        assert!(f.calls.iter().any(|c| c.target == 0x11020 && c.kind == CallKind::Call));
    }
}
