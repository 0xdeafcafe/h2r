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

    /// The table's words are the only image words.
    fn holds(&self, words: &BTreeSet<u32>) -> BTreeSet<u32> {
        self.0.values().filter(|v| words.contains(v)).copied().collect()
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
    // [edx]: the callee loaded EDX through the EAX it was handed, which is
    // the caller's own entry EAX: a field of that, not a register return.
    let edx_store = stores.iter().find(|s| matches!(pairs(s).first(), Some((Base::Field(Root::Entry(Gpr::Eax), 8), _)))).unwrap();
    assert_eq!(verdict(edx_store), Verdict::Residue(Reason::PointerInMemory));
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
    // A callee whose cleanup is unknown, with `mov esp, ebp` between it and
    // the `ret`: nothing pins it (A6), so ESP stays unknown until EBP
    // gives it back.
    let indirect = func(0x1000, |a| {
        a.push(ebp)?;
        a.mov(ebp, esp)?;
        a.call(eax)?;
        a.mov(dword_ptr(esp + 4), eax)?;
        a.mov(esp, ebp)?;
        a.pop(ebp)?;
        a.ret()
    });
    let a = run(vec![indirect], &crate::NoImage);
    assert!(sites(&a, 0x1000, Op::Store).iter().any(|s| verdict(s) == Verdict::Residue(Reason::EspNotStatic)));
    assert!(a.results[&0x1000].pinned.is_empty());
    let r = &a.results[&0x1000];
    assert_eq!((r.summary.esp_delta, r.summary.esp_proven), (Some(4), true));
}

#[test]
fn an_unresolved_calls_cleanup_is_pinned_by_the_return() {
    // A stdcall through a pointer: two words pushed, ESP 4 below entry
    // after the call (the `add esp, 4` before `ret`), so the callee pops
    // its return address and both words.
    let stdcall = func(0x1000, |a| {
        a.sub(esp, 4)?;
        a.push(1)?;
        a.push(2)?;
        a.call(eax)?;
        a.mov(dword_ptr(esp), eax)?;
        a.add(esp, 4)?;
        a.ret()
    });
    let a = run(vec![stdcall], &crate::NoImage);
    let r = &a.results[&0x1000];
    assert_eq!(r.pinned.values().copied().collect::<Vec<_>>(), vec![12]);
    let st = sites(&a, 0x1000, Op::Store).into_iter().last().unwrap();
    assert_eq!(pairs(st), vec![(Base::Frame, Si::single(-4))]);
    assert_eq!(verdict(st), Verdict::Resolved(Class::Frame));
    assert!(st.addr.deps & crate::domain::DEP_A6 != 0);
    assert_eq!((r.summary.esp_delta, r.summary.esp_proven), (Some(4), true));
    assert_eq!(verdict(sites(&a, 0x1000, Op::Return)[0]), Verdict::Resolved(Class::Frame));
    // Two unresolved calls in a row: one equation, but every callee pops
    // at least its return address, so a total of 8 pins both at 4 (the
    // cdecl shape, the caller pops the arguments).
    let cdecl = func(0x1000, |a| {
        a.push(1)?;
        a.call(eax)?;
        a.push(2)?;
        a.call(ebx)?;
        a.add(esp, 8)?;
        a.ret()
    });
    let a = run(vec![cdecl], &crate::NoImage);
    assert_eq!(a.results[&0x1000].pinned.values().copied().collect::<Vec<_>>(), vec![4, 4]);
    // Paths that need different ESP after one call contradict a static
    // stack depth: nothing is pinned.
    let contradiction = func(0x1000, |a| {
        let mut other = a.create_label();
        a.call(eax)?;
        a.test(eax, eax)?;
        a.je(other)?;
        a.ret()?;
        a.set_label(&mut other)?;
        a.pop(ecx)?;
        a.ret()
    });
    let a = run(vec![contradiction], &crate::NoImage);
    assert!(a.results[&0x1000].pinned.is_empty());
    assert_eq!(verdict(sites(&a, 0x1000, Op::Return)[0]), Verdict::Residue(Reason::EspNotStatic));
    // A pinned callee proves its own stack change; its caller's ESP
    // carries A6.
    let callee = func(0x2000, |a| {
        a.call(eax)?;
        a.ret_1(4)
    });
    let caller = func(0x1100, |a| {
        a.push(0x0050_0000)?;
        a.call(0x2000u64)?;
        a.mov(dword_ptr(esp - 4), 0)?;
        a.ret()
    });
    let a = run(vec![callee, caller], &crate::NoImage);
    let s = &a.results[&0x2000].summary;
    assert_eq!((s.esp_delta, s.esp_proven), (Some(8), true));
    let st = sites(&a, 0x1100, Op::Store).into_iter().last().unwrap();
    assert_eq!(pairs(st), vec![(Base::Frame, Si::single(-4))]);
    assert!(st.addr.deps & crate::domain::DEP_A6 != 0);
}

#[test]
fn a_stack_probe_a1_misreads_is_pinned_instead() {
    // `_chkstk`'s shape: it moves ESP down by EAX and returns with `ret`,
    // so A1 alone says it pops 4.
    let probe = func(0x2100, |a| {
        a.pop(ecx)?;
        a.sub(esp, eax)?;
        a.push(ecx)?;
        a.ret()
    });
    let f = func(0x1000, |a| {
        a.mov(eax, 0x100)?;
        a.call(0x2100u64)?;
        a.mov(dword_ptr(esp), 1)?;
        a.add(esp, 0x100)?;
        a.ret()
    });
    let a = run(vec![probe, f], &crate::NoImage);
    let s = &a.results[&0x2100].summary;
    assert_eq!((s.esp_delta, s.esp_proven), (Some(4), false));
    let r = &a.results[&0x1000];
    assert_eq!(r.pinned.values().copied().collect::<Vec<_>>(), vec![-0xfc]);
    assert_eq!(r.over_a1.len(), 1);
    let st = sites(&a, 0x1000, Op::Store).into_iter().last().unwrap();
    assert_eq!(pairs(st), vec![(Base::Frame, Si::single(-0x100))]);
    assert_eq!(verdict(sites(&a, 0x1000, Op::Return)[0]), Verdict::Resolved(Class::Frame));
}

#[test]
fn an_unresolved_call_keeps_the_callee_saved_registers_on_a7() {
    // The direct call first: the saved ESI is not among the slots the
    // unresolved call's arguments may be (A3).
    let f = || {
        func(0x1000, |a| {
            a.push(esi)?;
            a.mov(esi, 0x0050_0000)?;
            a.call(0x2000u64)?;
            a.lea(ebp, dword_ptr(esp - 0x10))?;
            a.call(eax)?;
            a.mov(dword_ptr(esi + 4), 1)?;
            a.mov(dword_ptr(ecx), 1)?;
            a.pop(esi)?;
            a.ret()
        })
    };
    let leaf = || func(0x2000, |a| a.ret());
    let a = run(vec![f(), leaf()], &crate::NoImage);
    assert_eq!(a.passes.kept, crate::walk::CALLEE_SAVED);
    let st = non_frame(&a, 0x1000, Op::Store);
    assert_eq!(st[0].addr.as_const(), Some(0x0050_0004));
    assert!(st[0].addr.deps & crate::domain::DEP_A7 != 0);
    // ECX is not kept.
    assert_eq!(verdict(st[1]), Verdict::Residue(Reason::IndirectCallee));
    // EBP points into the frame, but the callee does not read it: the
    // saved ESI survives, so the function keeps ESI and does not use it.
    let s = &a.results[&0x1000].summary;
    assert!(s.preserves(Gpr::Esi), "{s:?}");
    assert!(!live_in(&a, 0x1000).unwrap().regs.contains(&Gpr::Esi));
    // Without A7 every register is the callee's.
    let functions: BTreeMap<u32, IrFunction> = BTreeMap::from([(0x1000, f()), (0x2000, leaf())]);
    let a = crate::analyse_keeping(&functions, &crate::NoImage, &BTreeMap::new(), 0);
    let st = non_frame(&a, 0x1000, Op::Store);
    assert_eq!(verdict(st[0]), Verdict::Residue(Reason::IndirectCallee));
    // A pointer target that changes EBX is listed as A7's exception.
    let clobbers = func(0x3000, |a| {
        a.mov(ebx, 5)?;
        a.ret()
    });
    let taker = func(0x1200, |a| {
        a.mov(dword_ptr(0x0070_0000), 0x3000)?;
        a.ret()
    });
    let a = run(vec![f(), leaf(), clobbers, taker], &crate::NoImage);
    assert_eq!(a.passes.violations.iter().map(|(f, r, _)| (*f, *r)).collect::<Vec<_>>(), vec![(0x3000, Gpr::Ebx)]);
    assert_eq!(non_frame(&a, 0x1000, Op::Store)[0].addr.as_const(), Some(0x0050_0004));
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
fn a_virtual_call_through_a_vtable_the_walk_knows_resolves() {
    // The object lives in the frame; its vtable pointer is a constant
    // table in read-only data.
    let image = Table(BTreeMap::from([(0x0001_0004, 0x3000)]));
    let method = func(0x3000, |a| a.ret_1(4));
    let f = func(0x1000, |a| {
        a.sub(esp, 4)?;
        a.mov(dword_ptr(esp), 0x0001_0000)?;
        a.mov(ecx, esp)?;
        a.mov(eax, dword_ptr(ecx))?;
        a.push(7)?;
        a.call(dword_ptr(eax + 4))?;
        a.mov(dword_ptr(esp), 0)?;
        a.add(esp, 4)?;
        a.ret()
    });
    let a = run(vec![method, f], &image);
    let c = sites(&a, 0x1000, Op::Call);
    assert_eq!(c[0].targets, Some(vec![0x3000]));
    // The method's `ret 4` applies: ESP is exact without A6.
    let st = sites(&a, 0x1000, Op::Store).into_iter().last().unwrap();
    assert_eq!(pairs(st), vec![(Base::Frame, Si::single(-4))]);
    assert!(st.addr.deps & crate::domain::DEP_A6 == 0);
    assert!(a.results[&0x1000].pinned.is_empty());
}

#[test]
fn a_virtual_call_on_an_object_the_caller_built_binds_its_vtable() {
    // The caller builds the object in its frame and hands it in ECX; the
    // callee's `call [[ecx]+4]` resolves from the bound vtable (A4).
    let image = Table(BTreeMap::from([(0x0001_0004, 0x3000)]));
    let method = func(0x3000, |a| a.ret());
    let callee = func(0x2000, |a| {
        a.mov(eax, dword_ptr(ecx))?;
        a.call(dword_ptr(eax + 4))?;
        a.ret()
    });
    let caller = func(0x1000, |a| {
        a.sub(esp, 8)?;
        a.mov(dword_ptr(esp), 0x0001_0000)?;
        a.mov(dword_ptr(esp + 4), 0)?;
        a.mov(ecx, esp)?;
        a.call(0x2000u64)?;
        a.add(esp, 8)?;
        a.ret()
    });
    let a = run(vec![method, callee, caller], &image);
    let c = sites(&a, 0x2000, Op::Call);
    assert_eq!(c[0].targets, Some(vec![0x3000]));
    assert!(c[0].addr.deps & crate::domain::DEP_A4 != 0);
}

#[test]
fn a_call_with_several_targets_joins_their_summaries() {
    let image = Table(BTreeMap::from([(0x0001_0000, 0x3000), (0x0001_0004, 0x3010)]));
    let t0 = func(0x3000, |a| {
        a.mov(esi, 0x0060_0000)?;
        a.ret()
    });
    let t1 = func(0x3010, |a| {
        a.mov(esi, 0x0060_0010)?;
        a.ret()
    });
    let f = func(0x1000, |a| {
        a.mov(eax, dword_ptr(esp + 4))?;
        a.and(eax, 1)?;
        a.call(dword_ptr(eax * 4 + 0x0001_0000))?;
        a.mov(dword_ptr(esi), 1)?;
        a.ret()
    });
    let a = run(vec![t0, t1, f], &image);
    let st = non_frame(&a, 0x1000, Op::Store);
    assert_eq!(pairs(st[0]), vec![(Base::Abs, Si::range(0x0060_0000, 0x0060_0010, 0x10))]);
    assert_eq!(verdict(st[0]), Verdict::Resolved(Class::Indexed));
}

#[test]
fn the_passes_run_until_no_new_target_resolves() {
    // 0x1000 calls through a table to 0x3000, which returns 0x4000 in EAX;
    // only once 0x3000 has a summary does `call eax` resolve, and only
    // once 0x4000 has one does its `ret 4` apply.
    let image = Table(BTreeMap::from([(0x0001_0000, 0x3000)]));
    let f = func(0x1000, |a| {
        a.call(dword_ptr(0x0001_0000))?;
        a.push(1)?;
        a.call(eax)?;
        a.mov(dword_ptr(esp - 4), 0)?;
        a.ret()
    });
    let getter = func(0x3000, |a| {
        a.mov(eax, 0x4000)?;
        a.ret()
    });
    let target = func(0x4000, |a| a.ret_1(4));
    let a = run(vec![f, getter, target], &image);
    assert_eq!(a.passes.passes, 3, "{:?}", a.passes);
    assert!(a.passes.settled);
    let c = sites(&a, 0x1000, Op::Call);
    assert_eq!(c[1].targets, Some(vec![0x4000]));
    let st = sites(&a, 0x1000, Op::Store).into_iter().last().unwrap();
    assert_eq!(pairs(st), vec![(Base::Frame, Si::single(-4))]);
    assert!(a.results[&0x1000].pinned.is_empty());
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

/// Writable words as the loader leaves them; no word held anywhere.
struct Loaded(BTreeMap<u32, u32>);

impl Image for Loaded {
    fn read_only(&self, _: u32, _: u32) -> Option<u32> {
        None
    }

    fn initial(&self, addr: u32) -> Option<u32> {
        self.0.get(&addr).copied()
    }

    fn holds(&self, _: &BTreeSet<u32>) -> BTreeSet<u32> {
        BTreeSet::new()
    }
}

/// The callee of the binding tests: stores through its first stack
/// argument and through ESI.
fn stores_through_arg_and_esi() -> IrFunction {
    func(0x2000, |a| {
        a.mov(eax, dword_ptr(esp + 4))?;
        a.mov(dword_ptr(eax + 8), 1)?;
        a.mov(dword_ptr(esi), 2)?;
        a.ret()
    })
}

fn passes(entry: u32, arg: u32, esi_value: u32) -> IrFunction {
    func(entry, |a| {
        a.mov(esi, esi_value)?;
        a.push(arg)?;
        a.call(0x2000u64)?;
        a.add(esp, 4)?;
        a.ret()
    })
}

fn non_frame(a: &Analysis, f: u32, op: Op) -> Vec<&Site> {
    sites(a, f, op).into_iter().filter(|s| !matches!(pairs(s).first(), Some((Base::Frame, _)))).collect()
}

#[test]
fn arguments_and_registers_bind_from_every_direct_caller() {
    let a = run(vec![stores_through_arg_and_esi(), passes(0x1000, 0x0050_0000, 0x0060_0000), passes(0x1100, 0x0050_0100, 0x0060_0010)], &crate::NoImage);
    let st = non_frame(&a, 0x2000, Op::Store);
    assert_eq!(pairs(st[0]), vec![(Base::Abs, Si::range(0x0050_0008, 0x0050_0108, 0x100))]);
    assert_eq!(pairs(st[1]), vec![(Base::Abs, Si::range(0x0060_0000, 0x0060_0010, 0x10))]);
    // Both rest on A4: the two calls are the callee's only callers.
    assert!(st.iter().all(|s| s.addr.deps & crate::domain::DEP_A4 != 0 && matches!(verdict(s), Verdict::Resolved(_))));
    let b = &a.binding;
    assert!(b.settled && b.bound_functions == 1 && b.bound_regs == 1 && b.bound_args == 1, "{b:?}");
    // The callee's own walk, for its summary and live in, is unbound.
    assert_eq!(live_in(&a, 0x2000).unwrap().regs, vec![Gpr::Esi]);
}

#[test]
fn a_function_whose_address_is_taken_stays_unbound() {
    // 0x1200 stores the callee's address: a pointer call may reach it with
    // any argument.
    let taker = func(0x1200, |a| {
        a.mov(dword_ptr(0x0070_0000), 0x2000)?;
        a.ret()
    });
    let a = run(vec![stores_through_arg_and_esi(), passes(0x1000, 0x0050_0000, 0x0060_0000), taker], &crate::NoImage);
    let st = non_frame(&a, 0x2000, Op::Store);
    assert_eq!(verdict(st[0]), Verdict::Residue(Reason::SymbolicArgument));
    assert_eq!(pairs(st[1]), vec![(Base::Root(Root::Entry(Gpr::Esi)), Si::single(0))]);
    assert_eq!(a.binding.address_taken, 1);
}

#[test]
fn a_frame_pointer_passed_down_lands_in_the_callers_frame() {
    let callee = func(0x2000, |a| {
        a.mov(eax, dword_ptr(esp + 4))?;
        a.mov(dword_ptr(eax), 1)?;
        a.ret()
    });
    // ESP at the call is the caller's entry ESP - 12; the callee enters
    // at - 16, so the caller's [entry - 8] is the callee's frame + 8.
    let caller = func(0x1000, |a| {
        a.sub(esp, 8)?;
        a.lea(eax, dword_ptr(esp))?;
        a.push(eax)?;
        a.call(0x2000u64)?;
        a.add(esp, 12)?;
        a.ret()
    });
    let a = run(vec![callee, caller], &crate::NoImage);
    let st = sites(&a, 0x2000, Op::Store);
    assert_eq!(st.len(), 1);
    assert_eq!(pairs(st[0]), vec![(Base::Frame, Si::single(8))]);
    assert_eq!(verdict(st[0]), Verdict::Resolved(Class::Frame));
}

#[test]
fn a_global_word_has_the_value_set_of_its_stores_and_its_loaded_value() {
    let image = Loaded(BTreeMap::from([(0x0050_0000, 0x0060_0000)]));
    let reader = || {
        func(0x1000, |a| {
            a.mov(eax, dword_ptr(0x0050_0000))?;
            a.mov(dword_ptr(eax + 4), 1)?;
            a.ret()
        })
    };
    let writer = func(0x1100, |a| {
        a.mov(dword_ptr(0x0050_0000), 0x0060_0100)?;
        a.ret()
    });
    let a = run(vec![reader(), writer], &image);
    let st = non_frame(&a, 0x1000, Op::Store);
    assert_eq!(pairs(st[0]), vec![(Base::Abs, Si::range(0x0060_0004, 0x0060_0104, 0x100))]);
    assert!(st[0].addr.deps & crate::domain::DEP_A5 != 0);
    assert_eq!(a.binding.global_words, 1);
    // A store of a value the analysis does not know takes the word's set
    // away: it is a pointer in a global again.
    let unknown = func(0x1100, |a| {
        a.mov(dword_ptr(0x0050_0000), ecx)?;
        a.ret()
    });
    let a = run(vec![reader(), unknown], &image);
    let st = non_frame(&a, 0x1000, Op::Store);
    assert_eq!(verdict(st[0]), Verdict::Residue(Reason::PointerInGlobal));
    assert_eq!(a.binding.global_words, 0);
}

#[test]
fn an_aligned_frame_keeps_its_slots_and_the_saved_registers() {
    let f = func(0x1000, |a| {
        a.push(ebp)?;
        a.mov(ebp, esp)?;
        a.and(esp, -16)?;
        a.sub(esp, 16)?;
        a.push(esi)?;
        a.mov(esi, 0x0050_0000)?;
        a.mov(dword_ptr(esp + 4), esi)?;
        a.mov(eax, dword_ptr(esp + 4))?;
        a.mov(dword_ptr(eax), 1)?;
        a.pop(esi)?;
        a.mov(esp, ebp)?;
        a.pop(ebp)?;
        a.ret()
    });
    let a = run(vec![f], &crate::NoImage);
    let s = &a.results[&0x1000].summary;
    assert!(s.preserves(Gpr::Esi) && s.preserves(Gpr::Ebp), "{s:?}");
    assert_eq!(s.esp_delta, Some(4));
    // The spill round-trips through the aligned frame.
    let st = non_frame(&a, 0x1000, Op::Store);
    assert_eq!(st.last().unwrap().addr.as_const(), Some(0x0050_0000));
}

#[test]
fn a_recursive_callee_binds_only_what_its_own_calls_pass() {
    let recursive = |pass: Option<u32>| {
        func(0x2000, move |a| {
            let mut out = a.create_label();
            a.mov(eax, dword_ptr(esp + 4))?;
            a.mov(dword_ptr(eax), 1)?;
            a.test(ecx, ecx)?;
            a.je(out)?;
            a.dec(ecx)?;
            match pass {
                Some(c) => a.push(c)?,
                None => a.push(eax)?,
            }
            a.call(0x2000u64)?;
            a.add(esp, 4)?;
            a.set_label(&mut out)?;
            a.ret()
        })
    };
    let caller = || {
        func(0x1000, |a| {
            a.push(0x0050_0000)?;
            a.call(0x2000u64)?;
            a.add(esp, 4)?;
            a.ret()
        })
    };
    // The recursive call hands the callee's own symbolic argument, which
    // is not context free: the argument stays unbound, its store residue.
    let a = run(vec![recursive(None), caller()], &crate::NoImage);
    let st = non_frame(&a, 0x2000, Op::Store);
    assert_eq!(verdict(st[0]), Verdict::Residue(Reason::SymbolicArgument));
    // A recursive call that passes a constant binds the join of both.
    let a = run(vec![recursive(Some(0x0050_0010)), caller()], &crate::NoImage);
    let st = non_frame(&a, 0x2000, Op::Store);
    assert_eq!(pairs(st[0]), vec![(Base::Abs, Si::range(0x0050_0000, 0x0050_0010, 0x10))]);
    assert!(a.binding.settled);
}

#[test]
fn own_deep_follows_a_register_passed_through_to_a_callee_that_reads_it() {
    // f stores ESI; g tail-calls f with ESI as it came; h calls a callee
    // that only returns ESI in EAX, and returns that.
    let f = func(0x1000, |a| {
        a.mov(dword_ptr(0x0050_0000), esi)?;
        a.ret()
    });
    let g = func(0x2000, |a| {
        a.mov(eax, 1)?;
        a.jmp(0x1000u64)
    });
    let k = func(0x3000, |a| {
        a.mov(eax, esi)?;
        a.ret()
    });
    let h = func(0x4000, |a| {
        a.call(0x3000u64)?;
        a.ret()
    });
    let a = run(vec![f, g, k, h], &crate::NoImage);
    let f = live_in(&a, 0x1000).unwrap();
    assert_eq!((f.own_regs.clone(), f.deep_regs.clone()), (vec![Gpr::Esi], vec![Gpr::Esi]));
    let g = live_in(&a, 0x2000).unwrap();
    assert!(g.own_regs.is_empty(), "g's own code does not read esi: {g:?}");
    assert_eq!(g.deep_regs, vec![Gpr::Esi], "g hands it on unchanged to f, whose own code reads it");
    // h's exit value is its ESI, through k's: a use, but not its own read
    // nor one it hands to a reader.
    let h = live_in(&a, 0x4000).unwrap();
    assert!(h.regs.contains(&Gpr::Esi), "{h:?}");
    assert!(!h.own_regs.contains(&Gpr::Esi) && !h.deep_regs.contains(&Gpr::Esi), "{h:?}");
}

#[test]
fn a_constant_or_a_low_byte_write_is_not_an_entry_read() {
    // `or ebx, -1` sets EBX; `mov ecx, 5` then `test cl, cl` reads the byte
    // just written.
    let f = func(0x1000, |a| {
        a.or(ebx, -1)?;
        a.mov(dword_ptr(0x0050_0000), ebx)?;
        a.mov(ecx, 5)?;
        a.test(cl, cl)?;
        a.mov(dword_ptr(0x0050_0004), ecx)?;
        a.and(edx, 0)?;
        a.mov(dword_ptr(0x0050_0008), edx)?;
        a.ret()
    });
    let a = run(vec![f], &crate::NoImage);
    let l = live_in(&a, 0x1000).unwrap();
    assert!(l.regs.is_empty() && l.own_regs.is_empty(), "{l:?}");
}

#[test]
fn a_register_the_caller_is_told_is_not_read_reaches_no_caller() {
    let f = func(0x1000, |a| {
        a.mov(dword_ptr(0x0050_0000), esi)?;
        a.ret()
    });
    let g = func(0x2000, |a| a.jmp(0x1000u64));
    let functions: BTreeMap<u32, IrFunction> = [f, g].into_iter().map(|f| (f.entry, f)).collect();
    let not_read: BTreeMap<u32, crate::domain::Deps> = BTreeMap::from([(0x1000, 1 << Gpr::Esi.index())]);
    let a = crate::analyse_with(&functions, &crate::NoImage, &BTreeMap::new(), &not_read);
    assert!(live_in(&a, 0x1000).unwrap().regs.is_empty());
    assert!(live_in(&a, 0x2000).is_none_or(|l| l.regs.is_empty() && l.deep_regs.is_empty()));
    assert_eq!(a.raw_uses[&0x1000] & (1 << Gpr::Esi.index()), 1 << Gpr::Esi.index(), "raw_uses keeps what the walk found");
}

#[test]
fn a_result_read_from_a_slot_of_a_register_the_function_is_told_it_does_not_read_is_not_a_read_of_it() {
    // k reserves a slot with `push ecx`, which an unresolved callee may
    // fill, and returns the slot; h stores k's result.
    let k = func(0x1000, |a| {
        a.push(ecx)?;
        a.call(dword_ptr(0x0050_0100))?;
        a.pop(eax)?;
        a.ret()
    });
    let h = func(0x2000, |a| {
        a.call(0x1000u64)?;
        a.mov(dword_ptr(0x0050_0000), eax)?;
        a.ret()
    });
    let functions: BTreeMap<u32, IrFunction> = [k, h].into_iter().map(|f| (f.entry, f)).collect();
    let ecx_bit = 1 << Gpr::Ecx.index();
    let plain = crate::analyse(&functions, &crate::NoImage, &BTreeMap::new());
    assert!(live_in(&plain, 0x2000).unwrap().own_regs.contains(&Gpr::Ecx), "without the fact, h's store reads ecx through k's result");
    let a = crate::analyse_with(&functions, &crate::NoImage, &BTreeMap::new(), &BTreeMap::from([(0x1000, ecx_bit)]));
    let h = live_in(&a, 0x2000).unwrap();
    assert!(!h.regs.contains(&Gpr::Ecx) && !h.own_regs.contains(&Gpr::Ecx), "{h:?}");
}
