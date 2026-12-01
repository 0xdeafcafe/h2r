//! Synthetic functions, assembled with iced and lowered by `lift`, through
//! the whole analysis.

use std::collections::{BTreeMap, BTreeSet};

use iced_x86::code_asm::*;
use iced_x86::{Decoder, DecoderOptions, FlowControl};
use ir::{Gpr, IrBlock, IrFunction};

use crate::domain::{Base, Reason, Root, Si};
use crate::report::{Class, Verdict, live_in, verdict};
use crate::walk::{Image, Op, Site};
use crate::{Analysis, analyse};

/// Assemble `body` at `entry` and lift it as one function: blocks split at
/// every branch target and after every transfer.
fn func(entry: u32, body: impl FnOnce(&mut CodeAssembler) -> Result<(), IcedError>) -> IrFunction {
    let mut a = CodeAssembler::new(32).unwrap();
    body(&mut a).unwrap();
    let bytes = a.assemble(u64::from(entry)).unwrap();
    let end = entry + bytes.len() as u32;
    let mut d = Decoder::with_ip(32, &bytes, u64::from(entry), DecoderOptions::NONE);
    let insns: Vec<_> = d.iter().collect();
    let mut leaders: BTreeSet<u32> = BTreeSet::from([entry]);
    for i in &insns {
        match i.flow_control() {
            FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch => {
                leaders.insert(i.near_branch32());
                leaders.insert(i.next_ip32());
            }
            FlowControl::Call | FlowControl::IndirectCall | FlowControl::Return | FlowControl::IndirectBranch => {
                leaders.insert(i.next_ip32());
            }
            _ => {}
        }
    }
    let env = lift::Env::default();
    let mut blocks: BTreeMap<u32, IrBlock> = BTreeMap::new();
    let mut cur: Option<u32> = None;
    for i in &insns {
        let pc = i.ip32();
        if leaders.contains(&pc) {
            cur = Some(pc);
            blocks.insert(pc, IrBlock { start: pc, insns: Vec::new() });
        }
        let inside = |t: u32| (entry..end).contains(&t);
        let site = match i.flow_control() {
            FlowControl::UnconditionalBranch if inside(i.near_branch32()) => lift::Site::LocalJump,
            FlowControl::UnconditionalBranch | FlowControl::IndirectBranch => lift::Site::Tail,
            FlowControl::Call | FlowControl::IndirectCall => lift::Site::Call { returns: true },
            _ => lift::Site::Plain,
        };
        let ir = lift::lower(i, &env, site);
        blocks.get_mut(&cur.unwrap()).unwrap().insns.push(ir);
    }
    IrFunction { entry, blocks, interior_entries: vec![], errors: vec![] }
}

/// A read-only table.
struct Table(BTreeMap<u32, u32>);

impl Image for Table {
    fn read_only(&self, addr: u32, bytes: u32) -> Option<u32> {
        (bytes == 4).then(|| self.0.get(&addr).copied()).flatten()
    }
}

fn run(list: Vec<IrFunction>, image: &dyn Image) -> Analysis {
    let functions: BTreeMap<u32, IrFunction> = list.into_iter().map(|f| (f.entry, f)).collect();
    analyse(&functions, image, &BTreeMap::new())
}

fn sites(a: &Analysis, f: u32, op: Op) -> Vec<&Site> {
    let mut v: Vec<&Site> = a.results[&f].sites.iter().filter(|s| s.op == op).collect();
    v.sort_by_key(|s| s.pc);
    v
}

fn pairs(s: &Site) -> Vec<(Base, Si)> {
    s.addr.set().map(<[_]>::to_vec).unwrap_or_default()
}

#[test]
fn a_callee_set_ecx_is_a_register_return_the_caller_uses() {
    // The callee leaves the record a global points at in ECX, and an
    // object field in EDX; it never touches EBX.
    let callee = func(0x2000, |a| {
        a.mov(ecx, dword_ptr(0x0050_0000))?;
        a.mov(edx, dword_ptr(eax + 8))?;
        a.ret()
    });
    let caller = func(0x1000, |a| {
        a.mov(ebx, 0x0070_0000)?;
        a.call(0x2000u64)?;
        a.mov(eax, dword_ptr(ecx + 0x10))?;
        a.mov(dword_ptr(edx), eax)?;
        a.mov(dword_ptr(ebx), eax)?;
        a.ret()
    });
    let a = run(vec![callee, caller], &crate::NoImage);
    let s = &a.results[&0x2000].summary;
    assert!(s.preserves(Gpr::Ebx) && s.preserves(Gpr::Esi) && !s.preserves(Gpr::Ecx) && !s.preserves(Gpr::Edx));
    assert_eq!(s.esp_delta, Some(4));
    let loads = sites(&a, 0x1000, Op::Load);
    // [ecx+0x10]: the field of the global's record.
    let ecx_load = loads.iter().find(|l| pairs(l).iter().any(|(b, _)| *b == Base::Root(Root::Global(0x0050_0000)))).expect("the load through ecx");
    assert_eq!(pairs(ecx_load), vec![(Base::Root(Root::Global(0x0050_0000)), Si::single(0x10))]);
    assert_eq!(verdict(ecx_load), Verdict::Residue(Reason::PointerInGlobal));
    let stores = sites(&a, 0x1000, Op::Store);
    // [edx]: what the callee left in EDX is its own register return.
    let edx_store = stores.iter().find(|s| matches!(pairs(s).first(), Some((Base::Root(Root::Ret { reg: Gpr::Edx, .. }), _)))).unwrap();
    assert_eq!(verdict(edx_store), Verdict::Residue(Reason::RegisterReturn));
    // [ebx]: kept across the call.
    assert!(stores.iter().any(|s| verdict(s) == Verdict::Resolved(Class::Absolute) && s.addr.as_const() == Some(0x0070_0000)));
    // The relations: ECX and EDX read after the call, both as pointers.
    let rels: BTreeSet<(Gpr, bool)> = a.results[&0x1000].relations.iter().map(|r| (r.reg, r.as_pointer)).collect();
    assert!(rels.contains(&(Gpr::Ecx, true)) && rels.contains(&(Gpr::Edx, true)));
    assert!(a.results[&0x1000].relations.iter().all(|r| r.callee == Some(0x2000)));
}

#[test]
fn a_callee_result_built_from_the_callers_register_is_translated() {
    // `lea ecx, [esi+0x3c]`: the caller's ESI is a constant.
    let callee = func(0x2000, |a| {
        a.lea(ecx, dword_ptr(esi + 0x3c))?;
        a.ret()
    });
    let caller = func(0x1000, |a| {
        a.mov(esi, 0x0060_0000)?;
        a.call(0x2000u64)?;
        a.mov(eax, dword_ptr(ecx + 4))?;
        a.ret()
    });
    let a = run(vec![callee, caller], &crate::NoImage);
    let load = sites(&a, 0x1000, Op::Load).into_iter().find(|l| !matches!(pairs(l).first(), Some((Base::Frame, _)))).unwrap();
    assert_eq!(load.addr.as_const(), Some(0x0060_0040));
    // The callee reads ESI: it is live in.
    assert_eq!(live_in(&a, 0x2000).unwrap().regs, vec![Gpr::Esi]);
}

#[test]
fn a_spill_through_the_frame_keeps_its_value() {
    let callee = func(0x2000, |a| {
        a.push(esi)?;
        a.mov(esi, 5)?;
        a.pop(esi)?;
        a.ret()
    });
    let caller = func(0x1000, |a| {
        a.sub(esp, 4)?;
        a.mov(dword_ptr(esp), 0x0050_0000)?;
        a.call(0x2000u64)?;
        a.mov(eax, dword_ptr(esp))?;
        a.mov(dword_ptr(eax), 1)?;
        a.mov(dword_ptr(esi + 4), 1)?;
        a.add(esp, 4)?;
        a.ret()
    });
    let a = run(vec![callee, caller], &crate::NoImage);
    assert!(a.results[&0x2000].summary.preserves(Gpr::Esi), "push/pop restores esi");
    // Saving and restoring is not a use.
    assert!(live_in(&a, 0x2000).unwrap().regs.is_empty());
    let stores = sites(&a, 0x1000, Op::Store);
    assert!(stores.iter().any(|s| s.addr.as_const() == Some(0x0050_0000)), "{stores:?}");
    assert!(stores.iter().any(|s| pairs(s) == vec![(Base::Root(Root::Entry(Gpr::Esi)), Si::single(4))]));
    assert_eq!(a.results[&0x1000].summary.esp_delta, Some(4));
}

#[test]
fn an_index_under_a_bounds_check_stays_in_its_array() {
    let f = func(0x1000, |a| {
        let mut out = a.create_label();
        a.mov(eax, dword_ptr(esp + 4))?;
        a.cmp(eax, 10)?;
        a.jae(out)?;
        a.mov(eax, dword_ptr(eax * 4 + 0x0050_0000))?;
        a.set_label(&mut out)?;
        a.ret()
    });
    let a = run(vec![f], &crate::NoImage);
    let l = sites(&a, 0x1000, Op::Load).into_iter().find(|s| pairs(s).iter().any(|(b, _)| *b == Base::Abs)).unwrap();
    assert_eq!(pairs(l), vec![(Base::Abs, Si::range(0x0050_0000, 0x0050_0024, 4))]);
    assert_eq!(verdict(l), Verdict::Resolved(Class::Indexed));
    // Unchecked, the same index is unbounded.
    let g = func(0x1000, |a| {
        a.mov(eax, dword_ptr(esp + 4))?;
        a.mov(eax, dword_ptr(eax * 4 + 0x0050_0000))?;
        a.ret()
    });
    let a = run(vec![g], &crate::NoImage);
    let l = sites(&a, 0x1000, Op::Load).into_iter().find(|s| !matches!(pairs(s).first(), Some((Base::Frame, _)))).unwrap();
    assert_eq!(pairs(l), vec![(Base::Near(0x0050_0000), Si::FULL)]);
    assert_eq!(verdict(l), Verdict::Residue(Reason::UnboundedIndex));
}

#[test]
fn ret_n_moves_the_callers_esp_exactly() {
    let callee = func(0x2000, |a| a.ret_1(8));
    let caller = func(0x1000, |a| {
        a.push(1)?;
        a.push(2)?;
        a.call(0x2000u64)?;
        a.mov(dword_ptr(esp + 4), eax)?;
        a.ret()
    });
    let a = run(vec![callee, caller], &crate::NoImage);
    assert_eq!(a.results[&0x2000].summary.esp_delta, Some(12));
    assert_eq!(a.results[&0x1000].summary.esp_delta, Some(4));
    let st = sites(&a, 0x1000, Op::Store).into_iter().last().unwrap();
    assert_eq!(pairs(st), vec![(Base::Frame, Si::single(4))]);
    assert_eq!(verdict(st), Verdict::Resolved(Class::Frame));
    // A callee whose cleanup is unknown leaves ESP unknown, with a reason.
    let indirect = func(0x1000, |a| {
        a.call(eax)?;
        a.mov(dword_ptr(esp + 4), eax)?;
        a.ret()
    });
    let a = run(vec![indirect], &crate::NoImage);
    let st = sites(&a, 0x1000, Op::Store).into_iter().last().unwrap();
    assert_eq!(verdict(st), Verdict::Residue(Reason::EspNotStatic));
    // Its callers take `ret`'s 4 on assumption A1, and the `ret` is a
    // residue site.
    let r = &a.results[&0x1000];
    assert_eq!((r.summary.esp_delta, r.summary.esp_proven), (Some(4), false));
    let ret = sites(&a, 0x1000, Op::Return).into_iter().last().unwrap();
    assert_eq!(verdict(ret), Verdict::Residue(Reason::EspNotStatic));
}

#[test]
fn an_indirect_call_through_a_constant_table_resolves() {
    let image = Table(BTreeMap::from([(0x0001_0000, 0x3000), (0x0001_0004, 0x3010)]));
    let t0 = func(0x3000, |a| a.ret());
    let t1 = func(0x3010, |a| a.ret());
    let f = func(0x1000, |a| {
        let mut out = a.create_label();
        a.mov(eax, dword_ptr(esp + 4))?;
        a.cmp(eax, 2)?;
        a.jae(out)?;
        a.call(dword_ptr(eax * 4 + 0x0001_0000))?;
        a.set_label(&mut out)?;
        a.ret()
    });
    let a = run(vec![t0, t1, f], &image);
    let c = sites(&a, 0x1000, Op::Call);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].targets, Some(vec![0x3000, 0x3010]));
    assert_eq!(verdict(c[0]), Verdict::Resolved(Class::Code));
    // Both targets' summaries apply: ESP comes back exact.
    assert_eq!(a.results[&0x1000].summary.esp_delta, Some(4));
}

#[test]
fn fs_accesses_are_thread_local() {
    let f = func(0x1000, |a| {
        a.mov(eax, dword_ptr(0x28).fs())?;
        a.mov(ecx, dword_ptr(eax + 0x10))?;
        a.ret()
    });
    let a = run(vec![f], &crate::NoImage);
    let loads: Vec<&Site> = sites(&a, 0x1000, Op::Load).into_iter().filter(|s| !matches!(pairs(s).first(), Some((Base::Frame, _)))).collect();
    assert!(loads[0].fs);
    assert_eq!(verdict(loads[0]), Verdict::Resolved(Class::Tls));
    assert_eq!(pairs(loads[1]), vec![(Base::Root(Root::Tls(0x28)), Si::single(0x10))]);
    assert_eq!(verdict(loads[1]), Verdict::Residue(Reason::PointerInTls));
}

#[test]
fn live_in_counts_uses_not_saves() {
    // The shape of the fixtures: ESI read at entry, EBX saved and restored,
    // CL a shift count.
    let f = func(0x1000, |a| {
        a.push(ebx)?;
        a.mov(ebx, 1)?;
        a.mov(eax, dword_ptr(esi + 0x9c))?;
        a.shl(eax, cl)?;
        a.pop(ebx)?;
        a.ret()
    });
    let a = run(vec![f], &crate::NoImage);
    let l = live_in(&a, 0x1000).unwrap();
    assert_eq!(l.regs, vec![Gpr::Ecx, Gpr::Esi]);
    assert!(a.results[&0x1000].summary.preserves(Gpr::Ebx));
    // A caller's use reaches through: g passes its EBX to f's ESI.
    let g = func(0x2000, |a| {
        a.mov(esi, ebx)?;
        a.call(0x1000u64)?;
        a.ret()
    });
    let mut list = vec![g];
    list.push(func(0x1000, |a| {
        a.mov(eax, dword_ptr(esi + 0x9c))?;
        a.ret()
    }));
    let a = run(list, &crate::NoImage);
    assert!(live_in(&a, 0x2000).unwrap().regs.contains(&Gpr::Ebx));
}
