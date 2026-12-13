//! Whole-image facts about floating-point exception state: whether any code
//! the image can run reads MXCSR's sticky exception flags, or the x87
//! status word's precision flag (PE) and C1. When nothing does, the emitter
//! may stop computing them in its native fast paths
//! (docs/recompiler/emit/fp-unread-flags.md).
//!
//! The decision is per group and conservative. A group is unread only when
//! every possible reader in live code is accounted for:
//!
//! - **Live code.** A function is live when the entry point reaches it, or
//!   any 32-bit word anywhere in the image (any section, any alignment,
//!   immediates included) holds an address inside it, or a live function
//!   branches, calls or falls into it. Instructions no function owns are
//!   always live, and so is every byte the analysis left unclaimed: such a
//!   byte that decodes as a reader keeps the group ([`Why::Unclaimed`]).
//! - **Stores of the state** (`stmxcsr`, `fnstsw`, `fnstenv`, `fnsave`):
//!   the stored bits are followed forward ([`scan`]) through registers,
//!   EFLAGS and memory, on every path, until they are dead. They may be
//!   moved, masked off, tested under an immediate that excludes them and
//!   loaded back into MXCSR with `ldmxcsr`. Anything else that could see a
//!   stored bit keeps the group ([`Why::Read`]): a branch on flags it fed,
//!   a call with it anywhere but dead stack, a return with it in EAX, EDX,
//!   EBX, ESI, EDI, EBP or memory the caller can see, an address computed
//!   from it, a load that may alias it, or a path the scan cannot follow
//!   ([`Why::Lost`]).
//! - **Control loads** (`ldmxcsr`, `fldcw`, `frstor`, `fldenv`, `fxrstor`):
//!   each must provably keep every exception masked, through the census's
//!   value resolution ([`crate::fpstats::Value`]), or the group is kept
//!   ([`Why::Unmask`]). On x87 an unmasked PE with the flag set raises #MF,
//!   so a load that might unmask is a reader of PE.
//! - **Whole-state saves** (`fxsave`) keep both groups ([`Why::WholeState`]).
//!
//! Function boundaries follow the MSVC x86 conventions: a callee may read
//! every register and the stack from ESP up; a caller may read EAX, EDX
//! and the callee-saved registers after a return, but not ECX or EFLAGS;
//! stack below ESP at a call or return is dead.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, Mnemonic, OpAccess,
    OpKind, Register, RflagsBits,
};
use xbe::Xbe;

use crate::fpstats::{self, Insn, Value};
use crate::{Analysis, is_code_section};

/// MXCSR's six sticky exception flags.
pub const MXCSR_FLAGS: u32 = 0x3f;
/// MXCSR's six exception masks.
pub const MXCSR_MASKS: u32 = 0x1f80;
/// The x87 status bits the native fast path stops computing: PE (bit 5)
/// and C1 (bit 9).
pub const X87_FLAGS: u32 = 0x220;
/// The x87 control word's six exception masks.
pub const X87_MASKS: u32 = 0x3f;
/// Instructions one forward scan may step through before it gives up.
const STEPS: usize = 4096;
/// Distinct states one scan may reach an address with before it gives up.
const STATES_PER_ADDRESS: usize = 8;

/// A group of floating-point exception state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// MXCSR bits 0-5.
    Mxcsr,
    /// x87 status word PE and C1 ([`X87_FLAGS`]).
    X87,
}

/// Why an instruction keeps a group exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    /// The stored bits reach something that can see them.
    Read,
    /// The scan could not follow them: an instruction the analysis did not
    /// decode, an indirect jump, or the step limit.
    Lost,
    /// A control load that may unmask an exception.
    Unmask,
    /// `fxsave` stores both groups with the rest of the state.
    WholeState,
    /// Bytes the analysis did not claim decode, at this address, as a
    /// reader or a control load.
    Unclaimed,
}

impl Why {
    fn label(self) -> &'static str {
        match self {
            Why::Read => "read",
            Why::Lost => "not followed",
            Why::Unmask => "may unmask",
            Why::WholeState => "whole-state save",
            Why::Unclaimed => "unclaimed bytes",
        }
    }
}

/// One instruction that keeps a group exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Observer {
    pub va: u32,
    pub why: Why,
}

/// What [`fp_facts`] decided.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FpFacts {
    /// What keeps MXCSR's sticky flags exact, by address.
    pub mxcsr: Vec<Observer>,
    /// What keeps x87 PE and C1 exact, by address.
    pub x87: Vec<Observer>,
    /// Functions found live and functions found dead.
    pub live: usize,
    pub dead: usize,
}

impl FpFacts {
    /// No live code reads MXCSR's sticky exception flags.
    pub fn mxcsr_flags_unread(&self) -> bool {
        self.mxcsr.is_empty()
    }

    /// No live code reads the x87 PE flag or C1.
    pub fn x87_flags_unread(&self) -> bool {
        self.x87.is_empty()
    }
}

/// Decide both groups for `xbe` under analysis `a`.
pub fn fp_facts(xbe: &Xbe, a: &Analysis) -> Result<FpFacts, xbe::Error> {
    let insns = fpstats::decode(xbe, a)?;
    let index: HashMap<u32, usize> = insns.iter().enumerate().map(|(i, x)| (x.ins.ip32(), i)).collect();
    let live = live_owners(xbe, a, &insns)?;
    let written = fpstats::written_absolute(&insns);
    let mut facts = FpFacts {
        live: a.functions.keys().filter(|f| live.contains(f)).count(),
        dead: a.functions.keys().filter(|f| !live.contains(f)).count(),
        ..Default::default()
    };
    let mut info = InstructionInfoFactory::new();
    for (k, x) in insns.iter().enumerate() {
        if !live.contains(&x.owner) {
            continue;
        }
        let i = &x.ins;
        let va = i.ip32();
        let keep = |g: Group, why: Why, facts: &mut FpFacts| {
            let list = match g {
                Group::Mxcsr => &mut facts.mxcsr,
                Group::X87 => &mut facts.x87,
            };
            list.push(Observer { va, why });
        };
        match i.mnemonic() {
            Mnemonic::Stmxcsr => {
                let mut t = Taint::default();
                if let Some(why) = t.seed_memory(i, 0, 4, MXCSR_FLAGS as u64) {
                    keep(Group::Mxcsr, why, &mut facts);
                } else if let Some(why) = scan(&insns, &index, k, t, Group::Mxcsr, &mut info) {
                    keep(Group::Mxcsr, why, &mut facts);
                }
            }
            Mnemonic::Fnstsw | Mnemonic::Fstsw => {
                let mut t = Taint::default();
                let seeded = if i.op0_kind() == OpKind::Register {
                    t.set(i.op0_register(), X87_FLAGS);
                    None
                } else {
                    t.seed_memory(i, 0, 2, X87_FLAGS as u64)
                };
                if let Some(why) = seeded.or_else(|| scan(&insns, &index, k, t, Group::X87, &mut info)) {
                    keep(Group::X87, why, &mut facts);
                }
            }
            // The status word sits at offset 4 of the 32-bit environment
            // image, which fnsave's area begins with.
            Mnemonic::Fnstenv | Mnemonic::Fstenv | Mnemonic::Fnsave | Mnemonic::Fsave => {
                let mut t = Taint::default();
                let seeded = t.seed_memory(i, 4, 2, X87_FLAGS as u64);
                if let Some(why) = seeded.or_else(|| scan(&insns, &index, k, t, Group::X87, &mut info)) {
                    keep(Group::X87, why, &mut facts);
                }
            }
            Mnemonic::Fxsave | Mnemonic::Fxsave64 => {
                keep(Group::Mxcsr, Why::WholeState, &mut facts);
                keep(Group::X87, Why::WholeState, &mut facts);
            }
            Mnemonic::Fxrstor | Mnemonic::Fxrstor64 => {
                keep(Group::Mxcsr, Why::Unmask, &mut facts);
                keep(Group::X87, Why::Unmask, &mut facts);
            }
            Mnemonic::Frstor | Mnemonic::Fldenv => keep(Group::X87, Why::Unmask, &mut facts),
            Mnemonic::Ldmxcsr => {
                let v = fpstats::resolve_mem(xbe, &insns, k, fpstats::mem_key(i), u32::MAX, &written, 0);
                if !masked(v, MXCSR_MASKS) || saved_by_other(&insns, k, Mnemonic::Ldmxcsr) {
                    keep(Group::Mxcsr, Why::Unmask, &mut facts);
                }
            }
            Mnemonic::Fldcw => {
                let v = fpstats::resolve_mem(xbe, &insns, k, fpstats::mem_key(i), 0xffff, &written, 0);
                if !masked(v, X87_MASKS) || saved_by_other(&insns, k, Mnemonic::Fldcw) {
                    keep(Group::X87, Why::Unmask, &mut facts);
                }
            }
            _ => {}
        }
    }
    unclaimed(xbe, a, &mut facts)?;
    facts.mxcsr.sort();
    facts.x87.sort();
    Ok(facts)
}

/// Does a resolved control value keep every bit of `masks` set? A saved
/// value is the control word or MXCSR as it was, masked by induction: the
/// thread starts masked (0x037f, 0x1f80) and every other load is checked.
fn masked(v: Value, masks: u32) -> bool {
    match v {
        Value::Const(c) => c & masks == masks,
        Value::Saved { and, or } => (and | or) & masks == masks,
        Value::Global { initial: Some(c), written: false, .. } => c & masks == masks,
        _ => false,
    }
}

/// [`fpstats::resolve_mem`] calls any `fnstcw`/`stmxcsr` store "saved".
/// The induction in [`masked`] needs the store to be of the same register
/// as the load: an `fldcw` of a saved MXCSR, or the reverse, is not.
fn saved_by_other(insns: &[Insn], at: usize, load: Mnemonic) -> bool {
    let other: &[Mnemonic] = match load {
        Mnemonic::Fldcw => &[Mnemonic::Stmxcsr],
        _ => &[Mnemonic::Fnstcw, Mnemonic::Fstcw],
    };
    insns[at.saturating_sub(fpstats::WINDOW)..at]
        .iter()
        .rev()
        .take_while(|x| !fpstats::stops_scan(&x.ins))
        .any(|x| other.contains(&x.ins.mnemonic()))
}

/// The owners of live code: see the module comment. Owner 0 (instructions
/// no function claims) is always live.
fn live_owners(xbe: &Xbe, a: &Analysis, insns: &[Insn]) -> Result<BTreeSet<u32>, xbe::Error> {
    let lo = a.ranges.iter().map(|r| r.0).min().unwrap_or(0);
    let hi = a.ranges.iter().map(|r| r.0 as u64 + r.1 as u64).max().unwrap_or(0);
    let owner_at = |va: u32| -> Option<u32> {
        if (va as u64) < lo as u64 || va as u64 >= hi {
            return None;
        }
        match a.claim(va) {
            Some(('I' | 'i', o)) => Some(o.unwrap_or(0)),
            _ => None,
        }
    };
    let mut by_owner: HashMap<u32, Vec<usize>> = HashMap::new();
    for (k, x) in insns.iter().enumerate() {
        by_owner.entry(x.owner).or_default().push(k);
    }
    let mut live = BTreeSet::new();
    let mut todo = Vec::new();
    let mark = |o: u32, live: &mut BTreeSet<u32>, todo: &mut Vec<u32>| {
        if live.insert(o) {
            todo.push(o);
        }
    };
    mark(0, &mut live, &mut todo);
    if let Some(o) = owner_at(xbe.entry) {
        mark(o, &mut live, &mut todo);
    }
    for s in &xbe.sections {
        let bytes = xbe.section_bytes(s)?;
        for w in bytes.windows(4) {
            if let Some(o) = owner_at(u32::from_le_bytes([w[0], w[1], w[2], w[3]])) {
                mark(o, &mut live, &mut todo);
            }
        }
    }
    while let Some(f) = todo.pop() {
        for &k in by_owner.get(&f).into_iter().flatten() {
            let i = &insns[k].ins;
            if matches!(i.op0_kind(), OpKind::NearBranch16 | OpKind::NearBranch32)
                && let Some(o) = owner_at(i.near_branch_target() as u32)
            {
                mark(o, &mut live, &mut todo);
            }
            let ends = matches!(
                i.flow_control(),
                FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch
            );
            if !ends && let Some(o) = owner_at(i.next_ip32()) {
                mark(o, &mut live, &mut todo);
            }
        }
    }
    Ok(live)
}

/// Every unclaimed code byte that decodes as a reader or control load of a
/// group keeps that group.
fn unclaimed(xbe: &Xbe, a: &Analysis, facts: &mut FpFacts) -> Result<(), xbe::Error> {
    for s in xbe.sections.iter().filter(|s| is_code_section(s)) {
        let bytes = xbe.section_bytes(s)?;
        let bytes = &bytes[..bytes.len().min(s.vsize as usize)];
        let mut dec = Decoder::with_ip(32, bytes, s.va as u64, DecoderOptions::NONE);
        for off in 0..bytes.len() {
            let va = s.va + off as u32;
            if !matches!(a.claim(va), Some(('?', _))) {
                continue;
            }
            dec.set_position(off).expect("offset is in the section");
            dec.set_ip(va as u64);
            let i = dec.decode();
            if i.is_invalid() {
                continue;
            }
            let (sse, x87) = match i.mnemonic() {
                Mnemonic::Stmxcsr | Mnemonic::Ldmxcsr => (true, false),
                Mnemonic::Fxsave | Mnemonic::Fxrstor | Mnemonic::Fxsave64 | Mnemonic::Fxrstor64 => (true, true),
                Mnemonic::Fnstsw
                | Mnemonic::Fstsw
                | Mnemonic::Fnstenv
                | Mnemonic::Fstenv
                | Mnemonic::Fnsave
                | Mnemonic::Fsave
                | Mnemonic::Fldcw
                | Mnemonic::Frstor
                | Mnemonic::Fldenv => (false, true),
                _ => (false, false),
            };
            let o = Observer { va, why: Why::Unclaimed };
            if sse {
                facts.mxcsr.push(o);
            }
            if x87 {
                facts.x87.push(o);
            }
        }
    }
    Ok(())
}

/// Where a memory cell lives. Offsets in [`Space::Stack`] are from ESP as
/// it was where the scan began; [`Space::Base`] is relative to a register
/// the scan has not seen written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Space {
    Stack,
    Base(Register),
    Abs,
    Fs,
}

/// Two different spaces may name the same bytes, except that the stack,
/// absolute addresses and FS-relative addresses do not overlap each other.
fn may_alias(a: Space, b: Space) -> bool {
    a == b || matches!(a, Space::Base(_)) || matches!(b, Space::Base(_))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Addr {
    At(Space, i64),
    Unknown,
}

/// Up to eight bytes of memory holding stored bits: bit `n` of `bits` is
/// bit `n` of the little-endian value at `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    space: Space,
    at: i64,
    len: u32,
    bits: u64,
}

fn width_mask(len: u32) -> u64 {
    if len >= 8 { u64::MAX } else { (1u64 << (8 * len)) - 1 }
}

/// Which stored bits are where, on one path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Taint {
    /// Per GPR, in encoding order (EAX..EDI), the stored bits it holds.
    regs: [u32; 8],
    /// EFLAGS depends on a stored bit.
    flags: bool,
    cells: Vec<Cell>,
    /// ESP relative to where the scan began, while known.
    esp: i64,
    esp_lost: bool,
}

/// A GPR's index, the shift of its field and the field's mask.
fn gpr(r: Register) -> Option<(usize, u32, u32)> {
    if !r.is_gpr() || r.size() > 4 {
        return None;
    }
    let i = (r.full_register32() as usize).wrapping_sub(Register::EAX as usize);
    if i >= 8 {
        return None;
    }
    Some(match r.size() {
        4 => (i, 0, u32::MAX),
        2 => (i, 0, 0xffff),
        _ if matches!(r, Register::AH | Register::CH | Register::DH | Register::BH) => (i, 8, 0xff),
        _ => (i, 0, 0xff),
    })
}

enum Step {
    Go(Vec<u32>),
    Stop,
    Seen(Why),
}

const STATUS_FLAGS: u32 =
    RflagsBits::OF | RflagsBits::SF | RflagsBits::ZF | RflagsBits::AF | RflagsBits::CF | RflagsBits::PF;

fn is_read(a: OpAccess) -> bool {
    matches!(a, OpAccess::Read | OpAccess::CondRead | OpAccess::ReadWrite | OpAccess::ReadCondWrite)
}

fn is_write(a: OpAccess) -> bool {
    matches!(a, OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite)
}

impl Taint {
    fn get(&self, r: Register) -> u32 {
        gpr(r).map_or(0, |(i, shift, mask)| (self.regs[i] >> shift) & mask)
    }

    fn set(&mut self, r: Register, v: u32) {
        if let Some((i, shift, mask)) = gpr(r) {
            self.regs[i] = (self.regs[i] & !(mask << shift)) | ((v & mask) << shift);
        }
    }

    /// Write `v` to `r`. Cells addressed through `r` lose their name.
    fn write_reg(&mut self, r: Register, v: u32) -> Result<(), Why> {
        if r.is_gpr() {
            let full = r.full_register32();
            if self.cells.iter().any(|c| c.space == Space::Base(full) && c.bits != 0) {
                return Err(Why::Lost);
            }
            if full == Register::ESP {
                return self.lose_esp();
            }
        }
        self.set(r, v);
        Ok(())
    }

    fn lose_esp(&mut self) -> Result<(), Why> {
        if self.cells.iter().any(|c| c.space == Space::Stack && c.bits != 0) {
            return Err(Why::Lost);
        }
        self.esp_lost = true;
        Ok(())
    }

    fn live(&self) -> bool {
        self.regs.iter().any(|r| *r != 0) || self.flags || self.cells.iter().any(|c| c.bits != 0)
    }

    /// Can anything outside see a stored bit when control leaves here
    /// with the stack from `floor` up still visible? `regs` are the
    /// registers that count.
    fn escapes(&self, floor: i64, regs: &[Register]) -> bool {
        regs.iter().any(|r| self.get(*r) != 0)
            || self.cells.iter().any(|c| {
                c.bits != 0 && (c.space != Space::Stack || self.esp_lost || c.at + c.len as i64 > floor)
            })
    }

    /// The address of a memory operand, or [`Addr::Unknown`]. An address
    /// computed from a stored bit is a read of it.
    fn addr(&self, seg: Register, base: Register, index: Register, disp: u64) -> Result<Addr, Why> {
        if self.get(base) != 0 || self.get(index) != 0 {
            return Err(Why::Read);
        }
        if index != Register::None {
            return Ok(Addr::Unknown);
        }
        if seg == Register::FS {
            return Ok(if base == Register::None { Addr::At(Space::Fs, disp as u32 as i64) } else { Addr::Unknown });
        }
        if seg == Register::GS {
            return Ok(Addr::Unknown);
        }
        Ok(match base {
            Register::None => Addr::At(Space::Abs, disp as u32 as i64),
            Register::ESP if self.esp_lost => Addr::Unknown,
            Register::ESP => Addr::At(Space::Stack, self.esp + disp as u32 as i32 as i64),
            r if r.is_gpr32() => Addr::At(Space::Base(r), disp as u32 as i32 as i64),
            _ => Addr::Unknown,
        })
    }

    fn operand_addr(&self, i: &Instruction) -> Result<Addr, Why> {
        self.addr(i.memory_segment(), i.memory_base(), i.memory_index(), i.memory_displacement32() as u64)
    }

    /// The stored bits a `len`-byte load at `a` gets.
    fn load(&self, a: Addr, len: u32) -> Result<u64, Why> {
        let mut out = 0u64;
        for c in self.cells.iter().filter(|c| c.bits != 0) {
            let Addr::At(space, at) = a else {
                return Err(Why::Read);
            };
            if space != c.space {
                if may_alias(space, c.space) {
                    return Err(Why::Read);
                }
                continue;
            }
            let (lo, hi) = (at.max(c.at), (at + len as i64).min(c.at + c.len as i64));
            if lo >= hi {
                continue;
            }
            if len > 8 {
                return Err(Why::Read);
            }
            let shift = (c.at - at) * 8;
            let v = if shift >= 0 { c.bits << shift } else { c.bits >> -shift };
            out |= v & width_mask(len);
        }
        Ok(out)
    }

    /// A `len`-byte store of `bits` at `a`, or a store that may land there
    /// when `sure` is false.
    fn store(&mut self, a: Addr, len: u32, bits: u64, sure: bool) -> Result<(), Why> {
        let Addr::At(space, at) = a else {
            return if bits != 0 { Err(Why::Read) } else { Ok(()) };
        };
        if sure {
            for c in self.cells.iter_mut().filter(|c| c.space == space) {
                for b in at.max(c.at)..(at + len as i64).min(c.at + c.len as i64) {
                    c.bits &= !(0xffu64 << ((b - c.at) * 8));
                }
            }
            self.cells.retain(|c| c.bits != 0);
        }
        if bits != 0 {
            if len > 8 {
                return Err(Why::Read);
            }
            self.cells.push(Cell { space, at, len, bits });
        }
        Ok(())
    }

    /// Start with `bits` in the `len` bytes at `offset` past `i`'s memory
    /// operand. `Some` when the place cannot be tracked.
    fn seed_memory(&mut self, i: &Instruction, offset: i64, len: u32, bits: u64) -> Option<Why> {
        match self.operand_addr(i) {
            Ok(Addr::At(space, at)) => {
                self.cells.push(Cell { space, at: at + offset, len, bits });
                None
            }
            Ok(Addr::Unknown) => Some(Why::Lost),
            Err(why) => Some(why),
        }
    }

    /// The stored bits in operand `k` of `i`, for the forms the special
    /// cases handle.
    fn operand(&self, i: &Instruction, k: u32) -> Result<u32, Why> {
        Ok(match i.op_kind(k) {
            OpKind::Register => self.get(i.op_register(k)),
            OpKind::Memory => {
                let len = i.memory_size().size() as u32;
                self.load(self.operand_addr(i)?, len)? as u32
            }
            _ => 0,
        })
    }

    fn write_operand(&mut self, i: &Instruction, k: u32, v: u32) -> Result<(), Why> {
        match i.op_kind(k) {
            OpKind::Register => self.write_reg(i.op_register(k), v),
            OpKind::Memory => {
                let len = i.memory_size().size() as u32;
                self.store(self.operand_addr(i)?, len, v as u64 & width_mask(len), true)
            }
            _ => Ok(()),
        }
    }

    /// One instruction.
    fn step(&mut self, i: &Instruction, group: Group, info: &mut InstructionInfoFactory) -> Step {
        match self.step_inner(i, group, info) {
            Ok(s) => s,
            Err(why) => Step::Seen(why),
        }
    }

    fn step_inner(&mut self, i: &Instruction, group: Group, info: &mut InstructionInfoFactory) -> Result<Step, Why> {
        use Register::{EAX, EBP, EBX, EDI, EDX, ESI};
        let next = i.next_ip32();
        let m = i.mnemonic();
        let op_size = |k: u32| -> u32 {
            match i.op_kind(k) {
                OpKind::Register => i.op_register(k).size() as u32,
                OpKind::Memory => i.memory_size().size() as u32,
                _ => 4,
            }
        };
        let imm = |k: u32| -> Option<u32> { fpstats::is_imm(i.op_kind(k)).then(|| i.immediate(k) as u32) };
        match i.flow_control() {
            FlowControl::Return => {
                // A return pops its address and any immediate count; the
                // caller sees the stack above that.
                let floor = self.esp + 4 + if i.op_count() > 0 { i.immediate16() as i64 } else { 0 };
                return Ok(if self.escapes(floor, &[EAX, EDX, EBX, ESI, EDI, EBP]) {
                    Step::Seen(Why::Read)
                } else {
                    Step::Stop
                });
            }
            FlowControl::Call | FlowControl::IndirectCall => {
                let all = [EAX, Register::ECX, EDX, EBX, ESI, EDI, EBP];
                return Ok(if self.escapes(self.esp, &all) { Step::Seen(Why::Read) } else { Step::Stop });
            }
            FlowControl::ConditionalBranch => {
                if self.flags && i.rflags_read() != 0 {
                    return Err(Why::Read);
                }
                if (m == Mnemonic::Jecxz || m == Mnemonic::Jcxz || i.is_loop() || i.is_loopcc())
                    && self.get(Register::ECX) != 0
                {
                    return Err(Why::Read);
                }
                return Ok(Step::Go(vec![i.near_branch_target() as u32, next]));
            }
            FlowControl::UnconditionalBranch => {
                return Ok(if matches!(i.op0_kind(), OpKind::NearBranch16 | OpKind::NearBranch32) {
                    Step::Go(vec![i.near_branch_target() as u32])
                } else {
                    Step::Seen(Why::Lost)
                });
            }
            FlowControl::IndirectBranch
            | FlowControl::Interrupt
            | FlowControl::Exception
            | FlowControl::XbeginXabortXend => return Err(Why::Lost),
            FlowControl::Next => {}
        }
        // ESP written explicitly other than by push and pop.
        let writes_esp = i.op_count() > 0
            && i.op0_kind() == OpKind::Register
            && i.op0_register().full_register32() == Register::ESP;
        if writes_esp && !matches!(m, Mnemonic::Push | Mnemonic::Pop) {
            self.generic_reads(i, info)?;
            match fpstats::esp_change(i) {
                Some(d) if !self.esp_lost => self.esp += d as i64,
                _ => self.lose_esp()?,
            }
            return Ok(Step::Go(vec![next]));
        }
        let two = i.op_count() == 2;
        match m {
            Mnemonic::Mov if two => {
                let v = self.operand(i, 1)?;
                self.write_operand(i, 0, v)?;
            }
            Mnemonic::Movzx if two => {
                let v = self.operand(i, 1)?;
                self.write_operand(i, 0, v)?;
            }
            Mnemonic::Movsx if two => {
                let mut v = self.operand(i, 1)?;
                let bits = 8 * op_size(1);
                if v >> (bits - 1) & 1 != 0 {
                    v |= u32::MAX << bits;
                }
                self.write_operand(i, 0, v)?;
            }
            Mnemonic::Push if i.op_count() == 1 => {
                let v = self.operand(i, 0)?;
                let d = i.stack_pointer_increment() as i64;
                if self.esp_lost {
                    if v != 0 {
                        return Err(Why::Lost);
                    }
                } else {
                    self.esp += d;
                    self.store(Addr::At(Space::Stack, self.esp), (-d) as u32, v as u64, true)?;
                }
            }
            Mnemonic::Pop if i.op_count() == 1 => {
                let d = i.stack_pointer_increment() as i64;
                let v = if self.esp_lost {
                    self.load(Addr::Unknown, d as u32)?
                } else {
                    self.load(Addr::At(Space::Stack, self.esp), d as u32)?
                };
                if !self.esp_lost {
                    self.esp += d;
                }
                self.write_operand(i, 0, v as u32)?;
            }
            Mnemonic::Xor | Mnemonic::Sub
                if two
                    && i.op0_kind() == OpKind::Register
                    && i.op1_kind() == OpKind::Register
                    && i.op0_register() == i.op1_register() =>
            {
                self.write_reg(i.op0_register(), 0)?;
                self.flags = false;
            }
            Mnemonic::And | Mnemonic::Or | Mnemonic::Xor | Mnemonic::Test | Mnemonic::Cmp
                if two && imm(1).is_some() =>
            {
                let (v, k) = (self.operand(i, 0)?, imm(1).unwrap_or(0));
                let (result, flags) = match m {
                    Mnemonic::And => (v & k, v & k != 0),
                    Mnemonic::Or => (v & !k, v & !k != 0),
                    Mnemonic::Test => (v, v & k != 0),
                    _ => (v, v != 0),
                };
                self.flags = flags;
                if matches!(m, Mnemonic::And | Mnemonic::Or | Mnemonic::Xor) {
                    self.write_operand(i, 0, result)?;
                }
            }
            Mnemonic::Shl | Mnemonic::Shr | Mnemonic::Sar if two && imm(1).is_some() => {
                let bits = 8 * op_size(0);
                let mask = if bits >= 32 { u32::MAX } else { (1u32 << bits) - 1 };
                let v = self.operand(i, 0)? & mask;
                let n = imm(1).unwrap_or(0) & 31;
                if n != 0 {
                    let mut r = match m {
                        Mnemonic::Shl => v << n,
                        _ => v >> n,
                    };
                    if m == Mnemonic::Sar && v >> (bits - 1) & 1 != 0 {
                        r |= mask & !(mask >> n);
                    }
                    self.flags = v != 0;
                    self.write_operand(i, 0, r & mask)?;
                }
            }
            // SAHF loads SF, ZF, AF, PF and CF from AH bits 7, 6, 4, 2, 0.
            Mnemonic::Sahf => self.flags |= self.get(Register::AH) & 0xd5 != 0,
            Mnemonic::Lahf => {
                let v = if self.flags { 0xff } else { 0 };
                self.write_reg(Register::AH, v)?;
            }
            // Bits stored from MXCSR may go back into it.
            Mnemonic::Ldmxcsr if group == Group::Mxcsr => {
                self.load(self.operand_addr(i)?, 4)?;
            }
            _ => self.generic(i, info)?,
        }
        Ok(Step::Go(vec![next]))
    }

    /// An instruction is a read of any stored bit it can see.
    fn generic_reads(&self, i: &Instruction, info: &mut InstructionInfoFactory) -> Result<(), Why> {
        if self.flags && i.rflags_read() != 0 {
            return Err(Why::Read);
        }
        let info = info.info(i);
        for r in info.used_registers() {
            if is_read(r.access()) && self.get(r.register()) != 0 {
                return Err(Why::Read);
            }
        }
        let moves_esp = i.stack_pointer_increment() != 0;
        for u in info.used_memory() {
            if !is_read(u.access()) {
                continue;
            }
            if moves_esp && u.base().full_register32() == Register::ESP {
                // Implicit stack accesses: handled by the caller.
                continue;
            }
            let a = self.addr(u.segment(), u.base(), u.index(), u.displacement())?;
            if self.load(a, u.memory_size().size() as u32)? != 0 {
                return Err(Why::Read);
            }
        }
        Ok(())
    }

    /// Anything not special-cased: a read of what it can see, and every
    /// register and memory operand it writes holds no stored bit after.
    fn generic(&mut self, i: &Instruction, info: &mut InstructionInfoFactory) -> Result<(), Why> {
        self.generic_reads(i, info)?;
        let moves_esp = i.stack_pointer_increment() != 0;
        if moves_esp && self.cells.iter().any(|c| c.space == Space::Stack && c.bits != 0) {
            return Err(Why::Lost);
        }
        let info = info.info(i);
        for u in info.used_memory() {
            if !is_write(u.access()) || (moves_esp && u.base().full_register32() == Register::ESP) {
                continue;
            }
            let a = self.addr(u.segment(), u.base(), u.index(), u.displacement())?;
            let sure = matches!(u.access(), OpAccess::Write | OpAccess::ReadWrite);
            self.store(a, u.memory_size().size() as u32, 0, sure)?;
        }
        let regs: Vec<_> = info.used_registers().iter().map(|r| (r.register(), r.access())).collect();
        for (r, access) in regs {
            if !is_write(access) || !r.is_gpr() {
                continue;
            }
            if r.full_register32() == Register::ESP {
                continue;
            }
            if self.cells.iter().any(|c| c.space == Space::Base(r.full_register32()) && c.bits != 0) {
                return Err(Why::Lost);
            }
            if matches!(access, OpAccess::Write | OpAccess::ReadWrite) {
                self.set(r, 0);
            }
        }
        if moves_esp {
            match fpstats::esp_change(i) {
                Some(d) if !self.esp_lost => self.esp += d as i64,
                _ => self.esp_lost = true,
            }
        }
        if i.rflags_modified() & STATUS_FLAGS == STATUS_FLAGS {
            self.flags = false;
        }
        Ok(())
    }
}

/// Follow the bits the instruction at `at` stored, on every path, until
/// they are dead. `Some` names why the group must be kept.
fn scan(
    insns: &[Insn],
    index: &HashMap<u32, usize>,
    at: usize,
    start: Taint,
    group: Group,
    info: &mut InstructionInfoFactory,
) -> Option<Why> {
    let mut todo = vec![(insns[at].ins.next_ip32(), start)];
    let mut seen: HashMap<u32, Vec<Taint>> = HashMap::new();
    let mut steps = 0;
    while let Some((mut va, mut t)) = todo.pop() {
        while t.live() {
            steps += 1;
            if steps > STEPS {
                return Some(Why::Lost);
            }
            let Some(&k) = index.get(&va) else {
                return Some(Why::Lost);
            };
            let states = seen.entry(va).or_default();
            if states.contains(&t) {
                break;
            }
            if states.len() >= STATES_PER_ADDRESS {
                return Some(Why::Lost);
            }
            states.push(t.clone());
            match t.step(&insns[k].ins, group, info) {
                Step::Seen(why) => return Some(why),
                Step::Stop => break,
                Step::Go(next) => {
                    for &n in &next[1..] {
                        todo.push((n, t.clone()));
                    }
                    va = next[0];
                }
            }
        }
    }
    None
}

impl fmt::Display for FpFacts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "\nexception flags no live code reads ({} live functions, {} dead):",
            self.live, self.dead
        )?;
        for (name, list) in [("MXCSR sticky flags", &self.mxcsr), ("x87 PE and C1", &self.x87)] {
            if list.is_empty() {
                writeln!(f, "  {name}: unread, the native fast path skips them")?;
                continue;
            }
            writeln!(f, "  {name}: kept, {} observers", list.len())?;
            let mut by: std::collections::BTreeMap<Why, Vec<u32>> = Default::default();
            for o in list {
                by.entry(o.why).or_default().push(o.va);
            }
            for (why, vas) in by {
                let first: Vec<String> = vas.iter().take(8).map(|v| format!("{v:#010x}")).collect();
                writeln!(f, "    {:<16} {:>5}: {}", why.label(), vas.len(), first.join(" "))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze;

    fn facts(code: &[u8]) -> FpFacts {
        facts_with(code, &[])
    }

    fn facts_with(code: &[u8], words: &[u32]) -> FpFacts {
        let mut c = vec![0xCCu8; 0x100];
        c[..code.len()].copy_from_slice(code);
        let data = crate::tests::xbe_full(&c, 0x100, words);
        let x = Xbe::parse(&data).unwrap();
        let a = analyze(&x).unwrap();
        fp_facts(&x, &a).unwrap()
    }

    fn whys(list: &[Observer]) -> Vec<Why> {
        list.iter().map(|o| o.why).collect()
    }

    #[test]
    fn a_read_modify_write_of_mxcsr_leaves_the_flags_unread() {
        #[rustfmt::skip]
        let f = facts(&[
            0x51,                         // push ecx
            0x0F, 0xAE, 0x1C, 0x24,       // stmxcsr [esp]
            0x58,                         // pop eax
            0x0D, 0x00, 0x80, 0x00, 0x00, // or eax, 8000h
            0x50,                         // push eax
            0x0F, 0xAE, 0x14, 0x24,       // ldmxcsr [esp]
            0x59,                         // pop ecx (volatile: dead at ret)
            0x33, 0xC0,                   // xor eax, eax
            0xC3,                         // ret
        ]);
        assert!(f.mxcsr_flags_unread(), "{f}");
        assert!(f.x87_flags_unread(), "{f}");
    }

    #[test]
    fn mxcsr_returned_in_eax_is_read() {
        #[rustfmt::skip]
        let f = facts(&[
            0x51,                   // push ecx
            0x0F, 0xAE, 0x1C, 0x24, // stmxcsr [esp]
            0x58,                   // pop eax
            0xC3,                   // ret: the caller gets MXCSR
        ]);
        assert_eq!(whys(&f.mxcsr), [Why::Read], "{f}");
    }

    #[test]
    fn testing_a_sticky_flag_is_a_read() {
        #[rustfmt::skip]
        let f = facts(&[
            0x51,                         // push ecx
            0x0F, 0xAE, 0x1C, 0x24,       // stmxcsr [esp]
            0x8B, 0x04, 0x24,             // mov eax, [esp]
            0xA9, 0x20, 0x00, 0x00, 0x00, // test eax, 20h (PE)
            0x75, 0x01,                   // jnz +1
            0x90,                         // nop
            0x59,                         // pop ecx
            0x33, 0xC0,                   // xor eax, eax
            0xC3,
        ]);
        assert_eq!(whys(&f.mxcsr), [Why::Read], "{f}");
    }

    #[test]
    fn masking_the_flags_off_before_testing_is_not_a_read() {
        #[rustfmt::skip]
        let f = facts(&[
            0x51,                         // push ecx
            0x0F, 0xAE, 0x1C, 0x24,       // stmxcsr [esp]
            0x8B, 0x04, 0x24,             // mov eax, [esp]
            0x25, 0xC0, 0xFF, 0xFF, 0xFF, // and eax, ~3Fh
            0x89, 0x04, 0x24,             // mov [esp], eax
            0xA9, 0x00, 0x80, 0x00, 0x00, // test eax, 8000h
            0x75, 0x01,                   // jnz +1
            0x90,                         // nop
            0x59,                         // pop ecx
            0xC3,
        ]);
        assert!(f.mxcsr_flags_unread(), "{f}");
    }

    /// An indirect reader keeps everything: a store through an unknown
    /// pointer, then an indirect call that could read it.
    #[test]
    fn an_indirect_reader_keeps_the_flags() {
        #[rustfmt::skip]
        let f = facts(&[
            0x0F, 0xAE, 0x19, // stmxcsr [ecx]
            0xFF, 0xD0,       // call eax
            0xC3,
        ]);
        assert_eq!(whys(&f.mxcsr), [Why::Read], "{f}");
        // A load through another pointer may alias the stored word.
        #[rustfmt::skip]
        let f = facts(&[
            0x51,                   // push ecx
            0x0F, 0xAE, 0x1C, 0x24, // stmxcsr [esp]
            0x8B, 0x03,             // mov eax, [ebx]
            0x59,                   // pop ecx
            0x33, 0xC0,             // xor eax, eax
            0xC3,
        ]);
        assert_eq!(whys(&f.mxcsr), [Why::Read], "{f}");
    }

    #[test]
    fn an_mxcsr_load_that_may_unmask_keeps_the_flags() {
        let f = facts(&[0x0F, 0xAE, 0x11, 0xC3]); // ldmxcsr [ecx]; ret
        assert_eq!(whys(&f.mxcsr), [Why::Unmask], "{f}");
        assert!(f.x87_flags_unread());
    }

    #[test]
    fn fxsave_keeps_both_groups() {
        let f = facts(&[0x0F, 0xAE, 0x01, 0xC3]); // fxsave [ecx]; ret
        assert_eq!(whys(&f.mxcsr), [Why::WholeState], "{f}");
        assert_eq!(whys(&f.x87), [Why::WholeState], "{f}");
    }

    #[test]
    fn a_compare_through_the_status_word_leaves_pe_and_c1_unread() {
        #[rustfmt::skip]
        let f = facts(&[
            0xD9, 0xE8,                   // fld1
            0xD9, 0xEE,                   // fldz
            0xDE, 0xD9,                   // fcompp
            0xDF, 0xE0,                   // fnstsw ax
            0xF6, 0xC4, 0x41,             // test ah, 41h
            0x75, 0x03,                   // jnz +3
            0x33, 0xC0,                   // xor eax, eax
            0xC3,                         // ret
            0xB8, 0x01, 0x00, 0x00, 0x00, // mov eax, 1
            0xC3,                         // ret
        ]);
        assert!(f.x87_flags_unread(), "{f}");
        // sahf loads neither PE nor C1.
        #[rustfmt::skip]
        let f = facts(&[
            0xD9, 0xE8, 0xD9, 0xEE, 0xDE, 0xD9, // fld1; fldz; fcompp
            0xDF, 0xE0,                         // fnstsw ax
            0x9E,                               // sahf
            0x7A, 0x01,                         // jp +1
            0x90,                               // nop
            0x33, 0xC0,                         // xor eax, eax
            0xC3,
        ]);
        assert!(f.x87_flags_unread(), "{f}");
    }

    #[test]
    fn reading_pe_from_the_status_word_keeps_it() {
        #[rustfmt::skip]
        let f = facts(&[
            0xDF, 0xE0,             // fnstsw ax
            0x66, 0x25, 0x20, 0x00, // and ax, 20h
            0xC3,                   // ret: PE in EAX
        ]);
        assert_eq!(whys(&f.x87), [Why::Read], "{f}");
        // setcc writes AL only: AH still holds C1 at the return.
        #[rustfmt::skip]
        let f = facts(&[
            0xDF, 0xE0,       // fnstsw ax
            0xF6, 0xC4, 0x01, // test ah, 1
            0x0F, 0x95, 0xC0, // setnz al
            0xC3,
        ]);
        assert_eq!(whys(&f.x87), [Why::Read], "{f}");
        assert!(f.mxcsr_flags_unread());
    }

    #[test]
    fn a_control_word_load_is_checked_for_masks() {
        // fldcw of a constant 0x027f: every exception masked.
        #[rustfmt::skip]
        let f = facts(&[
            0x68, 0x7F, 0x02, 0x00, 0x00, // push 27Fh
            0xD9, 0x2C, 0x24,             // fldcw [esp]
            0x59,                         // pop ecx
            0xC3,
        ]);
        assert!(f.x87_flags_unread(), "{f}");
        // 0x025f unmasks PE.
        #[rustfmt::skip]
        let f = facts(&[
            0x68, 0x5F, 0x02, 0x00, 0x00, // push 25Fh
            0xD9, 0x2C, 0x24,             // fldcw [esp]
            0x59,                         // pop ecx
            0xC3,
        ]);
        assert_eq!(whys(&f.x87), [Why::Unmask], "{f}");
        // Through an unknown pointer.
        let f = facts(&[0xD9, 0x29, 0xC3]); // fldcw [ecx]; ret
        assert_eq!(whys(&f.x87), [Why::Unmask], "{f}");
    }

    /// A function only a data word points at is live: its reader counts.
    #[test]
    fn a_function_named_by_a_data_word_is_live() {
        #[rustfmt::skip]
        let f = facts_with(&[
            0xC3,                   // entry: ret
            0xCC, 0xCC, 0xCC,
            0x51,                   // 0x11004: push ecx
            0x0F, 0xAE, 0x1C, 0x24, // stmxcsr [esp]
            0x58,                   // pop eax
            0xC3,                   // ret
        ], &[0x11004]);
        assert!(!f.mxcsr_flags_unread(), "{f}");
    }
}
