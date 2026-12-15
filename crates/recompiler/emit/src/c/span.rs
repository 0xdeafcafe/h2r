//! Prove a common base and constant byte offsets for straight-line RAM
//! sites. Only the address calculation is moved: guest loads, stores and
//! access charges stay at their original statements.
//!
//! The proof follows each register through the run as the group's entry
//! value of one register plus a constant, so ESP adjustments (`push`,
//! `pop`, `sub esp`), pointer steps (`add esi, 4`, `lea`) and copies
//! (`mov ebp, esp`) keep one base. A register written any other way is
//! unknown, and a site addressed through it ends the run.
use ir::{Addr, BinOp, Control, Expr, Gpr, Intrinsic, IrInsn, Segment, Slice, Stmt, Value, Width};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// An entry register's value plus `offset` (`reg: None`: the constant).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Address {
    reg: Option<Gpr>,
    offset: u32,
}

/// Each register's value in terms of the run's entry registers.
type Regs = [Option<Address>; 8];

/// The run's state between instructions.
#[derive(Clone, Copy)]
struct State {
    regs: Regs,
    /// A statement that may raise (an SSE intrinsic) ran inside the run.
    /// No store may follow it: `H2_SPAN` marks a watched page dirty when the
    /// group begins, which is exact only while every store member that
    /// follows the probe is sure to run.
    may_raise: bool,
}

impl State {
    fn entry() -> Self {
        let mut regs = [None; 8];
        for r in Gpr::ALL {
            regs[r.index()] = Some(Address {
                reg: Some(r),
                offset: 0,
            });
        }
        State {
            regs,
            may_raise: false,
        }
    }
}

fn address(v: Value, temps: &BTreeMap<u32, Address>) -> Option<Address> {
    match v {
        Value::Const {
            width: Width::W32,
            bits,
        } => Some(Address {
            reg: None,
            offset: bits as u32,
        }),
        Value::Temp(t) => temps.get(&t.id).copied(),
        _ => None,
    }
}

#[derive(Debug)]
struct Site {
    addr: Address,
    bytes: u32,
    rights: u32,
}

/// `insn`'s RAM sites in statement order, advancing `state` past it. `None`
/// when the instruction cannot sit inside a group: a helper, a branch, an
/// unprovable address, a store after a raising statement.
fn sites(insn: &IrInsn, state: &mut State) -> Option<Vec<Site>> {
    if insn.atomic.is_some() || insn.control != Control::Next {
        return None;
    }
    let mut temps = BTreeMap::new();
    let mut sites = Vec::new();
    for stmt in &insn.stmts {
        let (addr, bytes, rights) = match stmt {
            Stmt::ReadReg {
                dst,
                reg,
                slice: Slice::Full,
            } => {
                if let Some(a) = state.regs[reg.index()] {
                    temps.insert(dst.id, a);
                }
                continue;
            }
            Stmt::Assign {
                dst,
                expr: Expr::Binary { op, a, b },
            } if dst.width == Width::W32 => {
                if let (Some(a), Some(b)) = (address(*a, &temps), address(*b, &temps)) {
                    let result = match op {
                        BinOp::Add if a.reg.is_none() || b.reg.is_none() => Some(Address {
                            reg: a.reg.or(b.reg),
                            offset: a.offset.wrapping_add(b.offset),
                        }),
                        BinOp::Sub if b.reg.is_none() => Some(Address {
                            reg: a.reg,
                            offset: a.offset.wrapping_sub(b.offset),
                        }),
                        _ => None,
                    };
                    if let Some(r) = result {
                        temps.insert(dst.id, r);
                    }
                }
                continue;
            }
            Stmt::WriteReg { reg, slice, value } => {
                state.regs[reg.index()] = match slice {
                    Slice::Full => address(*value, &temps),
                    _ => None,
                };
                continue;
            }
            // Inline arithmetic on CpuAbi: no context, gate or guest
            // memory. A raise leaves the handler at its own PC, after the
            // members before it and before the ones after it.
            Stmt::Intrinsic {
                op: Intrinsic::Sse(_),
                ..
            } => {
                state.may_raise = true;
                continue;
            }
            Stmt::Load { addr, dst } => (addr, dst.width.bytes(), 1),
            Stmt::Store { .. } if state.may_raise => return None,
            Stmt::Store { addr, value } => (addr, value.width().bytes(), 2),
            Stmt::Assign { .. }
            | Stmt::ReadReg { .. }
            | Stmt::ReadFlag { .. }
            | Stmt::WriteFlag { .. }
            | Stmt::ReadEflags { .. }
            | Stmt::WriteEflags { .. }
            | Stmt::LazyFlags(_)
            | Stmt::ReadXmm { .. }
            | Stmt::WriteXmm { .. } => continue,
            _ => return None, // Includes every other helper, conditional, REP and alignment fault.
        };
        let Addr {
            seg: Segment::Flat,
            offset,
        } = addr
        else {
            return None;
        };
        if !matches!(bytes, 1 | 2 | 4 | 8 | 10 | 16) {
            return None;
        }
        sites.push(Site {
            addr: address(*offset, &temps)?,
            bytes,
            rights,
        });
    }
    Some(sites)
}

pub(super) struct Span {
    pub reg: Option<Gpr>,
    pub start: u32,
    pub len: u32,
    pub rights: u32,
    pub prefix: &'static str,
    pub offsets: VecDeque<u32>,
}

/// The group starting at `insns[0]`, its base `reg` read before that
/// instruction runs.
pub(super) fn group(insns: &[IrInsn], selectors: &BTreeSet<u32>) -> Option<Span> {
    let mut state = State::entry();
    let mut run = sites(insns.first()?, &mut state)?;
    let reg = run.first()?.addr.reg;
    if run.iter().any(|s| s.addr.reg != reg) {
        return None;
    }
    let bounds = |s: &Site| {
        let lo = i64::from(s.addr.offset as i32);
        (lo, lo + i64::from(s.bytes))
    };
    let mut lo = run.iter().map(|s| bounds(s).0).min()?;
    let mut hi = run.iter().map(|s| bounds(s).1).max()?;
    for insn in &insns[1..] {
        if selectors.contains(&insn.pc) {
            break;
        }
        let mut after = state;
        let Some(next) = sites(insn, &mut after) else {
            break;
        };
        if next.iter().any(|s| s.addr.reg != reg) {
            break;
        }
        let l = next.iter().map(|s| bounds(s).0).fold(lo, i64::min);
        let h = next.iter().map(|s| bounds(s).1).fold(hi, i64::max);
        if h - l > 4096 {
            break;
        }
        (lo, hi, state) = (l, h, after);
        run.extend(next);
    }
    if run.len() < 2 || hi - lo > 4096 {
        return None;
    }
    Some(Span {
        reg,
        start: lo as u32,
        len: (hi - lo) as u32,
        rights: run.iter().fold(0, |r, s| r | s.rights),
        prefix: if run.len() == 2 { "H2_PAIR" } else { "H2_SPAN" },
        offsets: run.iter().map(|s| (bounds(s).0 - lo) as u32).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_x86::code_asm::*;

    const BASE: u32 = 0x40_0000;

    fn lifted(body: impl FnOnce(&mut CodeAssembler) -> Result<(), IcedError>) -> Vec<IrInsn> {
        let mut a = CodeAssembler::new(32).unwrap();
        body(&mut a).unwrap();
        let code = a.assemble(u64::from(BASE)).unwrap();
        let env = lift::Env::default();
        iced_x86::Decoder::with_ip(32, &code, u64::from(BASE), iced_x86::DecoderOptions::NONE)
            .into_iter()
            .map(|i| lift::lower(&i, &env, lift::Site::Plain))
            .collect()
    }

    /// `(reg, start, len, rights, prefix, offsets)` of the group at `insns[at]`.
    fn shape(
        insns: &[IrInsn],
        at: usize,
    ) -> Option<(Option<Gpr>, u32, u32, u32, &'static str, Vec<u32>)> {
        let s = group(&insns[at..], &BTreeSet::new())?;
        Some((s.reg, s.start, s.len, s.rights, s.prefix, s.offsets.into()))
    }

    #[test]
    fn pushes_share_the_entry_stack_pointer() {
        let insns = lifted(|a| {
            a.push(eax)?;
            a.push(ecx)?;
            a.push(edx)?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((
                Some(Gpr::Esp),
                (-12i32) as u32,
                12,
                2,
                "H2_SPAN",
                vec![8, 4, 0]
            ))
        );
    }

    #[test]
    fn pops_and_a_stack_adjustment_stay_in_the_group() {
        let insns = lifted(|a| {
            a.pop(eax)?;
            a.add(esp, 8)?;
            a.pop(ecx)?;
            a.mov(edx, dword_ptr(esp))?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Esp), 0, 20, 1, "H2_SPAN", vec![0, 12, 16]))
        );
    }

    #[test]
    fn a_frame_pointer_copied_from_esp_joins_its_group() {
        let insns = lifted(|a| {
            a.push(ebp)?;
            a.mov(ebp, esp)?;
            a.sub(esp, 8)?;
            a.mov(dword_ptr(ebp - 4), eax)?;
            a.mov(dword_ptr(esp), ecx)?;
            a.mov(eax, dword_ptr(ebp + 8))?;
            a.ret()
        });
        // Entry ESP: ebp stored at -4, [ebp-4] at -8, [esp] at -12, [ebp+8] at +4.
        assert_eq!(
            shape(&insns, 0),
            Some((
                Some(Gpr::Esp),
                (-12i32) as u32,
                20,
                3,
                "H2_SPAN",
                vec![8, 4, 0, 16]
            ))
        );
    }

    #[test]
    fn pointer_steps_keep_the_base() {
        let insns = lifted(|a| {
            a.mov(eax, dword_ptr(esi))?;
            a.add(esi, 4)?;
            a.mov(ecx, dword_ptr(esi))?;
            a.lea(esi, ptr(esi + 8))?;
            a.mov(dword_ptr(esi - 4), eax)?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Esi), 0, 12, 3, "H2_SPAN", vec![0, 4, 8]))
        );
    }

    #[test]
    fn sse_arithmetic_between_loads_stays_in_the_group() {
        let insns = lifted(|a| {
            a.movss(xmm0, dword_ptr(ebx))?;
            a.mulss(xmm0, dword_ptr(ebx + 4))?;
            a.addss(xmm0, dword_ptr(ebx + 8))?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Ebx), 0, 12, 1, "H2_SPAN", vec![0, 4, 8]))
        );
    }

    #[test]
    fn no_store_follows_sse_arithmetic_in_a_group() {
        let insns = lifted(|a| {
            a.movss(xmm0, dword_ptr(ebx))?;
            a.mulss(xmm0, dword_ptr(ebx + 4))?;
            a.movss(dword_ptr(ebx + 8), xmm0)?;
            a.movss(dword_ptr(ebx + 12), xmm0)?;
            a.ret()
        });
        // Two loads only, then the stores group on their own.
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Ebx), 0, 8, 1, "H2_PAIR", vec![0, 4]))
        );
        assert_eq!(
            shape(&insns, 2),
            Some((Some(Gpr::Ebx), 8, 8, 2, "H2_PAIR", vec![0, 4]))
        );
        // A store before the arithmetic is fine.
        let insns = lifted(|a| {
            a.movss(dword_ptr(ebx), xmm1)?;
            a.mulss(xmm0, dword_ptr(ebx + 4))?;
            a.movss(xmm2, dword_ptr(ebx + 8))?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Ebx), 0, 12, 3, "H2_SPAN", vec![0, 4, 8]))
        );
    }

    #[test]
    fn a_base_loaded_from_memory_ends_the_group() {
        let insns = lifted(|a| {
            a.mov(esi, dword_ptr(esi + 4))?;
            a.mov(eax, dword_ptr(esi))?;
            a.mov(ecx, dword_ptr(esi + 4))?;
            a.ret()
        });
        assert_eq!(shape(&insns, 0), None);
        // The next instruction starts a group at the new value.
        assert_eq!(
            shape(&insns, 1),
            Some((Some(Gpr::Esi), 0, 8, 1, "H2_PAIR", vec![0, 4]))
        );
    }

    #[test]
    fn an_unprovable_stack_adjustment_ends_the_group() {
        let insns = lifted(|a| {
            a.push(eax)?;
            a.and(esp, -16)?;
            a.push(ecx)?;
            a.push(edx)?;
            a.ret()
        });
        assert_eq!(shape(&insns, 0), None);
        let insns = lifted(|a| {
            a.push(eax)?;
            a.mov(esp, dword_ptr(esp + 8))?;
            a.push(ecx)?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Esp), (-4i32) as u32, 12, 3, "H2_PAIR", vec![0, 8]))
        );
    }

    #[test]
    fn a_partial_write_of_the_base_ends_the_group() {
        let insns = lifted(|a| {
            a.mov(eax, dword_ptr(esi))?;
            a.mov(si, 0)?;
            a.mov(ecx, dword_ptr(esi + 4))?;
            a.mov(edx, dword_ptr(esi + 8))?;
            a.ret()
        });
        assert_eq!(shape(&insns, 0), None);
    }

    #[test]
    fn an_adjustment_past_a_page_ends_the_group() {
        let insns = lifted(|a| {
            a.push(eax)?;
            a.push(ecx)?;
            a.sub(esp, 0x2000)?;
            a.push(edx)?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Esp), (-8i32) as u32, 8, 2, "H2_PAIR", vec![4, 0]))
        );
    }

    #[test]
    fn another_base_ends_the_group() {
        let insns = lifted(|a| {
            a.mov(eax, dword_ptr(esi))?;
            a.mov(dword_ptr(esi + 4), eax)?;
            a.mov(ecx, dword_ptr(edi))?;
            a.mov(dword_ptr(esi + 8), ecx)?;
            a.ret()
        });
        assert_eq!(
            shape(&insns, 0),
            Some((Some(Gpr::Esi), 0, 8, 3, "H2_PAIR", vec![0, 4]))
        );
    }

    #[test]
    fn a_selector_ends_the_group() {
        let insns = lifted(|a| {
            a.push(eax)?;
            a.push(ecx)?;
            a.push(edx)?;
            a.ret()
        });
        let s = group(&insns, &BTreeSet::from([insns[2].pc])).unwrap();
        assert_eq!((s.prefix, Vec::from(s.offsets)), ("H2_PAIR", vec![4, 0]));
    }
}
