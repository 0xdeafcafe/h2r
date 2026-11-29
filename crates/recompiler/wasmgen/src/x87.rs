//! [`Intrinsic::X87`](ir::Intrinsic::X87) as calls to the imported
//! `h2x87_v1_*` helpers, after `crates/recompiler/clif/src/x87.rs`.
//!
//! A helper status with any of the top byte set goes to the handler's x87
//! failure case (#MF as event 14, else stop 12). `Mark` writes FIP/FOP/FCS
//! (and FDP/FDS) to `X87Abi` directly, so it is current at every helper
//! call and exit.

use ir::x87::{X87Format, X87Op, X87Src};
use ir::{IrInsn, Temp, Value, Width};
use wasm_encoder::Instruction as I;
use wasmgen_abi::{self as abi, cpu};

use crate::lower::{Lower, S, Unsupported, Val, tybits};

impl Lower<'_> {
    /// Call `h2x87_v1_<name>(X87Abi *, args...)`, `args` pushed by `push`;
    /// the status in a local.
    fn x87_call(&mut self, name: &str, push: impl FnOnce(&mut Self)) -> S {
        self.cpu_addr(cpu::X87);
        push(self);
        self.call(&format!("h2x87_v1_{name}"));
        self.hold()
    }

    /// `H2X87(pc, status)`: to the failure case unless OK.
    fn x87_check(&mut self, status: S, pc: u32) {
        self.push32(status);
        self.i(I::I32Const(abi::X87_STATUS_MASK as i32));
        self.i(I::I32And);
        let bad = self.hold();
        self.x87_fail_if(bad, status, pc);
    }

    /// The status's top byte: `(top, suppressed)`, and on to the failure
    /// case unless it is OK or SUPPRESS.
    fn x87_check_suppress(&mut self, status: S, pc: u32) -> S {
        self.push32(status);
        self.i(I::I32Const(abi::X87_STATUS_MASK as i32));
        self.i(I::I32And);
        let top = self.hold();
        self.push32(top);
        self.i(I::I32Const(abi::X87_SUPPRESS as i32));
        self.i(I::I32Eq);
        let supp = self.hold();
        // bad = !(supp || top == 0)
        self.push32(supp);
        self.push32(top);
        self.i(I::I32Eqz);
        self.i(I::I32Or);
        self.i(I::I32Eqz);
        let bad = self.hold();
        self.x87_fail_if(bad, status, pc);
        supp
    }

    /// The memory-source bits as the helpers' `uint64_t src`, or the
    /// register index.
    fn x87_src(&mut self, src: X87Src, args: &[Value]) -> Result<S, Unsupported> {
        Ok(match src {
            X87Src::St(i) => S::C(i as u64),
            _ => {
                let v = self.val(&args[0])?;
                self.as64(v)
            }
        })
    }

    fn zero_scratch(&mut self, bytes: u32) {
        let mut off = 0;
        while off < bytes {
            self.slot_store(off, Val { bits: 128, lo: S::C(0), hi: S::C(0) });
            off += 16;
        }
    }

    fn arg32(&mut self, args: &[Value], k: usize) -> Result<S, Unsupported> {
        let v = self.val(&args[k])?;
        Ok(self.as32(v))
    }

    pub(crate) fn x87(&mut self, op: X87Op, args: &[Value], dsts: &[Temp], insn: &IrInsn) -> Result<(), Unsupported> {
        let pc = insn.pc;
        let c = |v: u32| S::C(v as u64);
        match op {
            X87Op::Mark { fop, mem } => {
                self.store_cpu32(cpu::X87_FIP, c(pc));
                self.store_cpu(cpu::X87_FOP, Val { bits: 16, lo: c(fop as u32), hi: S::C(0) });
                self.store_cpu(cpu::X87_FCS, Val { bits: 16, lo: c(GUEST_CS), hi: S::C(0) });
                if mem {
                    let ea = self.arg32(args, 0)?;
                    self.store_cpu32(cpu::X87_FDP, ea);
                    self.store_cpu(cpu::X87_FDS, Val { bits: 16, lo: c(GUEST_DS), hi: S::C(0) });
                }
            }
            X87Op::Load(f) => {
                let name = format!("ld_{}", f.suffix());
                let st = match f {
                    X87Format::F32 | X87Format::I32 => {
                        let v = self.arg32(args, 0)?;
                        self.x87_call(&name, |l| l.push32(v))
                    }
                    X87Format::F64 | X87Format::I64 => {
                        let v = self.val(&args[0])?;
                        let v = self.as64(v);
                        self.x87_call(&name, |l| l.push64(v))
                    }
                    X87Format::I16 => {
                        let v = self.arg32(args, 0)?;
                        self.x87_call(&name, |l| {
                            l.push32(v);
                            l.i(I::I32Extend16S);
                        })
                    }
                    X87Format::F80 | X87Format::Bcd => {
                        let v = self.val(&args[0])?;
                        self.slot_store(0, v);
                        self.x87_call(&name, |l| l.slot_addr(0))
                    }
                };
                self.x87_check(st, pc);
            }
            X87Op::LoadConst(k) => {
                let st = self.x87_call("ld_const", |l| l.push32(c(k as u32)));
                self.x87_check(st, pc);
            }
            X87Op::LoadReg(i) => {
                let st = self.x87_call("ld_st", |l| l.push32(c(i as u32)));
                self.x87_check(st, pc);
            }
            X87Op::StoreConvert { to, src } => {
                // Results start at 0, as the C's declarations do.
                self.zero_scratch(32);
                let st = self.x87_call(&format!("st_{}", to.suffix()), |l| {
                    l.push32(c(src as u32));
                    l.slot_addr(0);
                    l.slot_addr(16);
                });
                // SUPPRESS: no write; anything else non-OK fails.
                let supp = self.x87_check_suppress(st, pc);
                self.push32(supp);
                self.i(I::I32Const(1));
                self.i(I::I32Xor);
                let w = self.def32(8);
                let value = self.slot_load(tybits(dsts[0].width), 0);
                let value = if dsts[0].width == Width::W80 {
                    self.push64(value.hi);
                    self.i(I::I64Const(0xffff));
                    self.i(I::I64And);
                    let h = self.t64();
                    self.set(h);
                    Val { hi: S::L(h), ..value }
                } else {
                    value
                };
                let sw = self.slot_load(16, 16);
                self.set_temp(dsts[0], value);
                self.set_temp(dsts[1], sw);
                self.set_temp(dsts[2], w);
            }
            X87Op::StoreCommit { pop } => {
                let sw = self.arg32(args, 0)?;
                let p = if pop { self.arg32(args, 1)? } else { S::C(0) };
                let st = self.x87_call("store_commit", |l| {
                    l.push32(sw);
                    l.push32(p);
                });
                self.x87_check(st, pc);
            }
            X87Op::StoreReg { dst, pop } => {
                let st = self.x87_call("st_st", |l| {
                    l.push32(c(dst as u32));
                    l.push32(c(pop as u32));
                });
                self.x87_check(st, pc);
            }
            X87Op::Arith { op, dst, src, pop } => {
                let sel = op as u32 | if pop { 0x100 } else { 0 };
                let dst = if matches!(src, X87Src::St(_)) { dst } else { 0 };
                let s = self.x87_src(src, args)?;
                let st = self.x87_call("arith", |l| {
                    l.push32(c(sel));
                    l.push32(c(dst as u32));
                    l.push32(c(src.kind()));
                    l.push64(s);
                });
                self.x87_check(st, pc);
            }
            X87Op::Unary(u) => {
                let st = self.x87_call("unary", |l| l.push32(c(u as u32)));
                self.x87_check(st, pc);
            }
            X87Op::Cmp { kind, src, pop, to_flags } => {
                let s = self.x87_src(src, args)?;
                let st = self.x87_call("cmp", |l| {
                    l.push32(c(kind as u32));
                    l.push32(c(src.kind()));
                    l.push64(s);
                    l.push32(c(pop as u32));
                    l.push32(c(to_flags as u32));
                });
                let supp = self.x87_check_suppress(st, pc);
                self.push32(st);
                self.i(I::I32Const(0x00ff_ffff));
                self.i(I::I32And);
                let payload = self.def32(32);
                self.set_temp(dsts[0], payload);
                self.set_temp(dsts[1], Val { bits: 8, lo: supp, hi: S::C(0) });
            }
            X87Op::Xam => {
                let st = self.x87_call("xam", |_| {});
                self.x87_check(st, pc);
            }
            X87Op::Xch(i) => {
                let st = self.x87_call("xch", |l| l.push32(c(i as u32)));
                self.x87_check(st, pc);
            }
            X87Op::Free { reg, pop } => {
                let st = self.x87_call("free", |l| {
                    l.push32(c(reg as u32));
                    l.push32(c(pop as u32));
                });
                self.x87_check(st, pc);
            }
            X87Op::IncStp | X87Op::DecStp => {
                let d = if op == X87Op::IncStp { 1 } else { u32::MAX };
                let st = self.x87_call("adj_top", |l| l.push32(c(d)));
                self.x87_check(st, pc);
            }
            X87Op::Cmov(i) => {
                let t = self.arg32(args, 0)?;
                let st = self.x87_call("cmov", |l| {
                    l.push32(c(i as u32));
                    l.push32(t);
                });
                self.x87_check(st, pc);
            }
            X87Op::LoadCw => {
                let cw = self.arg32(args, 0)?;
                let st = self.x87_call("ldcw", |l| l.push32(cw));
                self.x87_check(st, pc);
            }
            X87Op::Clex | X87Op::Init => {
                let st = self.x87_call(if op == X87Op::Clex { "clex" } else { "init" }, |_| {});
                self.x87_check(st, pc);
            }
            X87Op::SaveImage(e) => {
                self.zero_scratch(112);
                let st = self.x87_call("save_image", |l| {
                    l.push32(c(e as u32));
                    l.slot_addr(0);
                });
                self.x87_check(st, pc);
                let mut off = 0;
                for (t, w) in dsts.iter().zip(e.chunks()) {
                    let v = self.slot_load(tybits(*w), off);
                    self.set_temp(*t, v);
                    off += w.bytes();
                }
            }
            X87Op::SaveCommit(e) => {
                let st = self.x87_call("save_commit", |l| l.push32(c(e as u32)));
                self.x87_check(st, pc);
            }
            X87Op::LoadEnv(e) => {
                self.zero_scratch(112);
                let mut off = 0;
                for (a, w) in args.iter().zip(e.chunks()) {
                    let v = self.val(a)?;
                    self.slot_store(off, v);
                    off += w.bytes();
                }
                let st = self.x87_call("load_env", |l| {
                    l.push32(c(e as u32));
                    l.slot_addr(0);
                });
                self.x87_check(st, pc);
            }
            X87Op::Ftol2 => {
                self.zero_scratch(16);
                let st = self.x87_call("ftol2", |l| l.slot_addr(0));
                self.x87_check(st, pc);
                let v = self.slot_load(64, 0);
                self.set_temp(dsts[0], v);
            }
        }
        Ok(())
    }
}

/// The selectors `Mark` records (`H2_GUEST_CS`, `H2_GUEST_DS`).
const GUEST_CS: u32 = 0x0008;
const GUEST_DS: u32 = 0x0010;
