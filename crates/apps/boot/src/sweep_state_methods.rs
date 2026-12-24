//! Havok's three-axis sweep broadphase and its neighbours as native Rust: the
//! scratch arrays, node boxes and origin shifts, batch merge, removal and
//! defragmentation, the broadphase's creation and destruction, and the two
//! motion state changes. Guest memory is read and written in retail order,
//! callees and virtual methods stay guest calls with their retail return
//! addresses, and registers, flags, XMM and x87 are left as the original
//! leaves them.
//! See docs/recompiler/emit/lift-pruning.md.

mod arrays;
mod batch;
mod lifetime;
mod motion;
mod nodes;
#[cfg(test)]
mod tests;

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS, SW_ES};
use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:sweep-state";
pub(crate) const NAME: &str = "Sweep state method";

/// The Havok memory manager: `+0x10` allocates, `+0x14` frees, `+0x24` and
/// `+0x28` take and give back a block larger than the scratch stack.
const MEMORY: u32 = 0x48_0118;

const ARRAY_GROW: u32 = 0x2d_91d0;
const ARRAY_RESERVE: u32 = 0x2d_9160;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;

struct Site {
    entry: u32,
    /// The retail body's length to its last instruction and its fingerprint,
    /// so only those bytes bind.
    len: usize,
    hash: u64,
    /// The return addresses of the calls.
    resumes: &'static [u32],
    /// The direct callees.
    calls: &'static [u32],
    /// Runs from the entry or from a resume address.
    run: fn(&mut Op, u32) -> Step,
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(&mut Op, u32) -> Step,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        resumes,
        calls,
        run,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x2e_0000, 17, 0xbf42_4b87_7683_52e5, nodes::cache_size, &[], &[]),
    site(0x2e_0020, 249, 0x3a38_d6fa_7a68_eb95, nodes::node_aabb, &[], &[]),
    site(0x2e_0120, 156, 0x14e7_3395_f2d1_4f3e, nodes::shift_broadphase, &[0x2e_0156], &[]),
    site(0x2e_1640, 395, 0xe684_1d42_9c36_7458, nodes::shift_objects,
        &[0x2e_1724, 0x2e_1772], &[ARRAY_GROW]),
    site(0x2e_17d0, 36, 0xb6f5_53c9_d7b9_f3c9, arrays::release_halves, &[0x2e_17f2], &[]),
    site(0x2e_1850, 140, 0x57d4_6228_4281_9168, arrays::take_halves, &[0x2e_189e], &[]),
    site(0x2e_18e0, 151, 0x5c4f_ef58_97a0_5d39, arrays::give_halves,
        &[0x2e_192d, 0x2e_1966], &[]),
    site(0x2e_1980, 144, 0xfec6_6e0b_ea80_f954, arrays::take_nodes, &[0x2e_19d2], &[]),
    site(0x2e_1a10, 154, 0xa145_d155_69f4_7d01, arrays::give_nodes,
        &[0x2e_1a5f, 0x2e_1a99], &[]),
    site(0x2e_1ab0, 143, 0x2d5c_b38a_9321_d860, arrays::take_words, &[0x2e_1b01], &[]),
    site(0x2e_1b40, 155, 0x9e7c_441b_91ed_137d, arrays::give_words,
        &[0x2e_1b90, 0x2e_1bca], &[]),
    site(0x2e_1be0, 139, 0x1b62_1108_33f1_895a, arrays::take_bytes, &[0x2e_1c2d], &[]),
    site(0x2e_1c70, 148, 0xfeb1_6227_f48b_a752, arrays::give_bytes,
        &[0x2e_1cbc, 0x2e_1cf3], &[]),
    site(0x2e_2190, 476, 0xf303_6d27_a0b6_f16f, batch::merge,
        &[0x2e_21a7, 0x2e_2362], &[batch::TAKE_WORDS, batch::GIVE_WORDS]),
    site(0x2e_2370, 306, 0x3e38_395b_5cb0_ac1d, batch::sort_and_remove,
        &[0x2e_239b, 0x2e_2492], &[batch::SORT_PAIRS, ARRAY_RESERVE]),
    site(0x2e_3b00, 574, 0x75bd_438d_87a7_41ce, batch::defragment,
        &[0x2e_3b2b, 0x2e_3b41, 0x2e_3b58, 0x2e_3be0, 0x2e_3d0c, 0x2e_3d1a, 0x2e_3d2b],
        &[batch::TAKE_NODES, batch::TAKE_WORDS, batch::SORT_ENDPOINTS, batch::GIVE_WORDS,
          batch::GIVE_NODES]),
    site(0x2e_4f70, 125, 0xc998_b0ef_6563_c8e9, lifetime::create,
        &[0x2e_4fb9, 0x2e_4fdd], &[lifetime::CONSTRUCT]),
    site(0x2e_4ff0, 214, 0xab09_8e6b_86c0_de75, lifetime::destroy,
        &[0x2e_5056, 0x2e_5072, 0x2e_5089, 0x2e_50af], &[lifetime::DESTROY_EACH]),
    site(0x30_f380, 809, 0xfa05_541d_52b4_ec27, motion::to_dynamic,
        &[0x30_f3b6, 0x30_f3be, 0x30_f40c, 0x30_f42f, 0x30_f443, 0x30_f48e, 0x30_f4dd,
          0x30_f526, 0x30_f564, 0x30_f5be, 0x30_f5d0, 0x30_f5f7, 0x30_f63f, 0x30_f694],
        &[motion::ADD_ISLAND, motion::ADD_BROADPHASE, ARRAY_GROW, ARRAY_RESERVE,
          motion::STACK_ARRAY, motion::ISLAND_ADD_ENTITY, motion::ISLAND_REMOVE_ENTITY,
          motion::STACK_ARRAY_END]),
    site(0x30_f960, 473, 0x5454_21e0_fe08_d9c9, motion::to_fixed,
        &[0x30_f99f, 0x30_fa05, 0x30_fa12, 0x30_fa34, 0x30_fa54, 0x30_fa76, 0x30_faa3,
          0x30_fad9, 0x30_faea, 0x30_fb13, 0x30_fb24],
        &[ARRAY_GROW, motion::STACK_ARRAY, motion::ISLAND_ADD_ENTITY,
          motion::ISLAND_REMOVE_ENTITY, motion::SPLIT_CONSTRAINTS, motion::STACK_ARRAY_END]),
    site(0x37_4093, 22, 0x10c3_17b5_f853_348c, lifetime::unwind_far,
        &[0x37_40a8], &[lifetime::DESTROY_EACH]),
    site(0x37_41c3, 22, 0x0268_e3a1_19bc_76cf, lifetime::unwind_near,
        &[0x37_41d8], &[lifetime::DESTROY_EACH]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.calls.iter().copied())
        .filter(|&t| SITES.binary_search_by_key(&t, |s| s.entry).is_err())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown sweep state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate sweep state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected sweep state method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = (site.run)(
                &mut Op {
                    c: &mut *cpu,
                    m: &mut ctx.memory(),
                },
                site.entry,
            );
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = (site.run)(
                    &mut Op {
                        c: &mut *cpu,
                        m: &mut ctx.memory(),
                    },
                    pc,
                );
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// What is raised other than a memory fault travels as a zero-length fetch at
// the instruction, which no access makes, until the memory guard is released.
const SIMD: FaultReason = FaultReason::InvalidOperation;
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Step {
    let Err(fault) = &step else { return step };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let pc = fault.addr;
    let exception = match fault.reason {
        SIMD => GuestException::SimdException,
        PENDING => GuestException::FpError {
            status: cpu.x87.status,
        },
        UNMODELLED => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    cpu.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

struct Operands<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.mem.write_bytes(addr, data, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// The registers and memory a method runs on.
struct Op<'a> {
    c: &'a mut CpuAbi,
    m: &'a mut Guest,
}

impl Op<'_> {
    fn r8(&self, at: u32) -> Fault<u32> {
        self.m.u8(at).map(u32::from)
    }

    fn r16(&self, at: u32) -> Fault<u32> {
        Ok(u32::from(u16::from_le_bytes(self.m.read(at)?)))
    }

    fn r32(&self, at: u32) -> Fault<u32> {
        self.m.u32(at)
    }

    fn w8(&mut self, at: u32, v: u32) -> Fault {
        self.m.set_u8(at, v as u8)
    }

    fn w16(&mut self, at: u32, v: u32) -> Fault {
        self.m.write(at, (v as u16).to_le_bytes())
    }

    fn w32(&mut self, at: u32, v: u32) -> Fault {
        self.m.set_u32(at, v)
    }

    fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    /// The stack word at `esp + offset`.
    fn arg(&self, offset: u32) -> Fault<u32> {
        self.r32(self.sp(offset))
    }

    fn set_arg(&mut self, offset: u32, v: u32) -> Fault {
        self.w32(self.sp(offset), v)
    }

    fn push(&mut self, v: u32) -> Fault {
        push(self.c, self.m, v)
    }

    fn push_all(&mut self, values: &[u32]) -> Fault {
        values.iter().try_for_each(|&v| self.push(v))
    }

    fn pop(&mut self) -> Fault<u32> {
        pop(self.c, self.m)
    }

    fn call(&mut self, target: u32, resume: u32) -> Step {
        self.m.call(self.c, target, resume)
    }

    /// Call the virtual at `slot` of the table at `table`.
    fn virtual_call(&mut self, table: u32, slot: u32, resume: u32) -> Step {
        let target = self.r32(table.wrapping_add(slot))?;
        self.call(target, resume)
    }

    fn ret(&mut self, cleanup: u32) -> Step {
        self.m.ret(self.c, cleanup)
    }

    fn head(&self) -> u32 {
        self.c.fs_base
    }

    /// Link an exception frame: state -1, the handler and the previous head,
    /// which is in `eax`.
    fn link(&mut self, handler: u32) -> Fault {
        self.push_all(&[u32::MAX, handler])?;
        self.c.eax = self.r32(self.head())?;
        self.push(self.c.eax)?;
        self.w32(self.head(), self.c.esp)
    }

    /// `push ebp; mov ebp, esp; and esp, -16`.
    fn align(&mut self) -> Fault {
        self.push(self.c.ebp)?;
        self.c.ebp = self.c.esp;
        self.c.esp = self.and(self.c.esp, 0xffff_fff0);
        Ok(())
    }

    /// `mov esp, ebp; pop ebp; ret cleanup`.
    fn leave(&mut self, cleanup: u32) -> Step {
        self.c.esp = self.c.ebp;
        self.c.ebp = self.pop()?;
        self.ret(cleanup)
    }

    // Integer flags.

    fn logic(&mut self, v: u32) -> u32 {
        logic_flags(self.c, v);
        v
    }

    /// `test` or `and` of a byte.
    fn logic8(&mut self, v: u32) {
        logic_flags(self.c, v as u8 as i8 as u32);
    }

    fn and(&mut self, a: u32, b: u32) -> u32 {
        self.logic(a & b)
    }

    fn or(&mut self, a: u32, b: u32) -> u32 {
        self.logic(a | b)
    }

    fn zero(&mut self) -> u32 {
        self.logic(0)
    }

    fn cmp(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 32);
    }

    fn cmp8(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 8);
    }

    fn cmp16(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 16);
    }

    fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.c, a, b);
        a.wrapping_add(b)
    }

    fn sub(&mut self, a: u32, b: u32) -> u32 {
        sub_flags(self.c, a, b, 32);
        a.wrapping_sub(b)
    }

    fn inc(&mut self, a: u32) -> u32 {
        inc_flags(self.c, a);
        a.wrapping_add(1)
    }

    /// `dec`: CF keeps its value and its definedness.
    fn dec(&mut self, a: u32) -> u32 {
        let (carry, defined) = (self.c.eflags & 1, self.c.eflags_defined & 1);
        let r = self.sub(a, 1);
        self.c.eflags = self.c.eflags & !1 | carry;
        self.c.eflags_defined = self.c.eflags_defined & !1 | defined;
        r
    }

    /// `inc dword [at]`.
    fn inc_word(&mut self, at: u32) -> Fault {
        let v = self.r32(at)?;
        self.w32(at, v.wrapping_add(1))?;
        inc_flags(self.c, v);
        Ok(())
    }

    /// A shift by one or more: CF the last bit out, OF defined only for one.
    fn shifted(&mut self, r: u32, count: u32, carry: u32, overflow: u32) -> u32 {
        self.logic(r);
        self.c.eflags |= carry;
        if count == 1 {
            self.c.eflags |= overflow << 11;
        } else {
            self.c.eflags_defined &= !0x800;
        }
        r
    }

    /// `shl`, `count` below 32; none leaves the flags.
    fn shl(&mut self, a: u32, count: u32) -> u32 {
        if count == 0 {
            return a;
        }
        let carry = a >> (32 - count) & 1;
        self.shifted(a << count, count, carry, (a << count >> 31) ^ carry)
    }

    /// `sar`, `count` from 1 to 31.
    fn sar(&mut self, a: u32, count: u32) -> u32 {
        let carry = (a >> (count - 1)) & 1;
        self.shifted((a as i32 >> count) as u32, count, carry, 0)
    }

    fn zf(&self) -> bool {
        self.c.eflags & 0x40 != 0
    }

    fn sf(&self) -> bool {
        self.c.eflags & 0x80 != 0
    }

    /// `jb`.
    fn below(&self) -> bool {
        self.c.eflags & 1 != 0
    }

    /// `jl`.
    fn less(&self) -> bool {
        (self.c.eflags >> 7 ^ self.c.eflags >> 11) & 1 != 0
    }

    /// `jle`.
    fn not_greater(&self) -> bool {
        self.zf() || self.less()
    }

    /// `push 4; push array; call grow`.
    fn grow(&mut self, array: u32, resume: u32) -> Step {
        self.push_all(&[4, array])?;
        self.call(ARRAY_GROW, resume)
    }

    // XMM and x87.

    /// `movaps xmm, m128`.
    fn load_vector(&mut self, x: usize, at: u32) -> Fault {
        let mut v = [0; 16];
        self.m.read_bytes(at, &mut v, 16)?;
        self.c.xmm[x] = v;
        Ok(())
    }

    /// `movaps m128, xmm`.
    fn store_vector(&mut self, at: u32, x: usize) -> Fault {
        self.m.write_bytes(at, &self.c.xmm[x], 16)
    }

    /// `addps` or `subps` of XMM `y` into `x`; an unmasked exception leaves it.
    fn packed(&mut self, pc: u32, op: SseOp, x: usize, y: usize) -> Fault {
        let args = [
            u128::from_le_bytes(self.c.xmm[x]),
            u128::from_le_bytes(self.c.xmm[y]),
        ];
        let r = ir::interp::sse_op(&mut self.c.mxcsr, op, &args).map_err(|_| raise(pc, SIMD))?;
        self.c.xmm[x] = r.to_le_bytes();
        Ok(())
    }

    fn xorps(&mut self, x: usize, y: usize) {
        let r = u128::from_le_bytes(self.c.xmm[x]) ^ u128::from_le_bytes(self.c.xmm[y]);
        self.c.xmm[x] = r.to_le_bytes();
    }

    /// The retail instruction `bytes` at `pc`, its memory operand at
    /// `operand`, with its last-instruction record.
    fn x87(&mut self, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
        // Every instruction here waits: check ES before memory.
        if self.c.x87.status & SW_ES != 0 {
            return Err(raise(pc, PENDING));
        }
        let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
        let mut state = lifted::cpu::to_interp(self.c);
        let mut io = Operands {
            mem: self.m,
            fault: None,
        };
        if recomp::x87::exec(&mut state, &mut io, &ins).is_err() {
            return Err(io.fault.unwrap_or_else(|| raise(pc, UNMODELLED)));
        }
        let after = lifted::cpu::from_interp(&state);
        self.c.x87 = after.x87;
        self.c.eflags = after.eflags;
        self.c.eflags_defined = after.eflags_defined;
        self.c.x87.instruction_pointer = pc;
        self.c.x87.instruction_selector = GUEST_CS;
        self.c.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
        if let Some(address) = operand {
            self.c.x87.data_pointer = address;
            self.c.x87.data_selector = GUEST_DS;
        }
        Ok(())
    }

    /// An instruction with a memory operand.
    fn x87m(&mut self, pc: u32, bytes: &[u8], at: u32) -> Fault {
        self.x87(pc, bytes, Some(at))
    }

    /// An instruction on the register stack alone.
    fn fpu(&mut self, pc: u32, bytes: &[u8]) -> Fault {
        self.x87(pc, bytes, None)
    }
}
