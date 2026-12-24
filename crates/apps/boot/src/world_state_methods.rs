//! The Havok world's setup, add and remove, island walk, construction info and
//! teardown methods, as native Rust. Guest memory is read and written in
//! retail order, callees and virtual methods stay guest calls with their
//! retail return addresses, the exception frames are linked as retail links
//! them, and registers, flags, XMM and x87 are left as the original leaves
//! them.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::x87::{GUEST_CS, GUEST_DS, SW_ES};
use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:world-state";
pub(crate) const NAME: &str = "World state method";

/// The Havok memory manager: `+0x10` allocates, `+0x14` frees, `+0x24` and
/// `+0x28` take and give back a block larger than the scratch stack.
const MEMORY: u32 = 0x48_0118;
const HALF: u32 = 0x45_dbbc;
const ONE: u32 = 0x45_dbc0;

const RELEASE_REFERENCE: u32 = 0x27_9740;
const FREE_SIZED: u32 = 0x2d_7240;
const ARRAY_GROW: u32 = 0x2d_91d0;
const ADD_FILTER: u32 = 0x2e_5a20;
const REMOVE_CONSTRAINT_ISLANDS: u32 = 0x30_ccd0;
const ALL_ENTITIES: u32 = 0x30_ced0;
const ALL_CONSTRAINTS: u32 = 0x30_cf70;
const ALL_ACTIONS: u32 = 0x30_d0c0;
const REQUEST_MERGE: u32 = 0x30_d160;
const RELEASE_ENTITY: u32 = 0x30_d400;
const STACK_ARRAY: u32 = 0x30_d870;
const STACK_ARRAY_END: u32 = 0x30_d900;
const ARRAY_APPEND: u32 = 0x30_c650;
const ADD_ISLAND: u32 = 0x30_c8e0;
const ADD_BROADPHASE: u32 = 0x30_df80;
const REMOVE_PHANTOM: u32 = 0x30_e5e0;
const COLLECTOR_END: u32 = 0x30_dc80;
const PENDING_REMOVES: u32 = 0x30_f6b0;
const REMOVE_ENTITY: u32 = 0x30_f800;
const NEW_ISLAND_ADD: u32 = 0x31_6c90;
const ISLAND_ADD_ENTITY: u32 = 0x31_6d60;
const NEW_ISLAND: u32 = 0x31_71a0;
const PROCESS_PAIRS: u32 = 0x31_73f0;
const ENTITY_ADDED: u32 = 0x31_8010;
const ENTITY_LISTENERS: u32 = 0x31_8080;
const PHANTOM_ADDED: u32 = 0x31_8160;
const PHANTOM_REMOVED: u32 = 0x31_81d0;
const WORLD_DELETED: u32 = 0x31_84d0;
const NEW_AGENT_FACTORY: u32 = 0x31_8b90;
const NEW_CONSTRAINT_FACTORY: u32 = 0x31_9080;
const PAIRS_END: u32 = 0x37_28b0;
const PAIRS_UPDATE: u32 = 0x37_28c0;
const PAIRS_SORT: u32 = 0x37_2b50;

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint, so only those bytes bind.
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
    site(0x30_c110, 26, 0x9975_125b_bb46_79d4, free_shape, &[0x30_c128], &[]),
    site(0x30_c130, 24, 0xa26c_a0fe_4adb_2a28, free_solver, &[0x30_c147], &[]),
    site(0x30_c150, 26, 0x02b9_6bce_b3ed_b86d, free_listener, &[0x30_c168], &[]),
    site(0x30_c200, 293, 0xd117_7cc6_8888_ea1c, get_cinfo, &[], &[]),
    site(0x30_c330, 110, 0x7439_651b_f606_d81d, set_cinfo, &[], &[]),
    site(0x30_c4d0, 37, 0x4ac8_d1c2_bfb3_a721, contact_point_added, &[], &[]),
    site(0x30_c760, 14, 0x3224_0a27_6814_9bf4, init_filters, &[], &[]),
    site(0x30_c770, 359, 0x509c_a7c2_e80b_853f, setup_factories,
        &[0x30_c79f, 0x30_c7b7, 0x30_c7ce, 0x30_c7e6, 0x30_c7fb, 0x30_c826, 0x30_c830,
          0x30_c83a, 0x30_c84b, 0x30_c862, 0x30_c873, 0x30_c88b, 0x30_c89c, 0x30_c8c4],
        &[NEW_CONSTRAINT_FACTORY, NEW_AGENT_FACTORY, ADD_FILTER, RELEASE_REFERENCE]),
    site(0x30_c8e0, 333, 0x59d0_d035_0131_000f, add_entity_island,
        &[0x30_c931, 0x30_c94b, 0x30_c963, 0x30_c97e, 0x30_c9ba, 0x30_c9d4, 0x30_c9ff,
          0x30_ca18],
        &[NEW_ISLAND, NEW_ISLAND_ADD, ARRAY_GROW]),
    site(0x30_cf70, 336, 0x7ef6_0272_81fe_367c, all_constraints,
        &[0x30_cfb7, 0x30_cfd8, 0x30_d057, 0x30_d078], &[ARRAY_GROW]),
    site(0x30_d480, 695, 0x03e0_9d27_252b_d273, owned_objects,
        &[0x30_d4c1, 0x30_d4f5, 0x30_d51a, 0x30_d545, 0x30_d580, 0x30_d5a8, 0x30_d5cc,
          0x30_d5ff, 0x30_d624, 0x30_d64f, 0x30_d674, 0x30_d6a4, 0x30_d6c9, 0x30_d6f4,
          0x30_d716],
        &[ALL_ENTITIES, ARRAY_APPEND, ALL_CONSTRAINTS, ALL_ACTIONS, ARRAY_GROW]),
    site(0x30_d740, 143, 0xe3f2_0b42_8188_44b1, stack_array, &[0x30_d791], &[]),
    site(0x30_d7d0, 155, 0x084a_dd35_72c9_aa1c, stack_array_end, &[0x30_d820, 0x30_d85a], &[]),
    site(0x30_dce0, 667, 0x1d5e_37cf_e398_9ad2, refilter_phantom,
        &[0x30_dd13, 0x30_dd2b, 0x30_dd40, 0x30_ddba, 0x30_ddf5, 0x30_de32, 0x30_de74,
          0x30_de8f, 0x30_dea8, 0x30_ded9, 0x30_defd, 0x30_df2e, 0x30_df56, 0x30_df67],
        &[STACK_ARRAY, ARRAY_GROW, STACK_ARRAY_END]),
    site(0x30_df80, 442, 0xea18_d7d4_64b1_9611, add_broadphase,
        &[0x30_dfc4, 0x30_dff5, 0x30_e00e, 0x30_e086, 0x30_e0c3, 0x30_e0ff, 0x30_e115,
          0x30_e126],
        &[STACK_ARRAY, PAIRS_UPDATE, PROCESS_PAIRS, COLLECTOR_END, STACK_ARRAY_END]),
    site(0x30_e3b0, 255, 0x6897_1040_672c_de08, add_action,
        &[0x30_e3fb, 0x30_e433, 0x30_e442, 0x30_e452, 0x30_e46b, 0x30_e499],
        &[ISLAND_ADD_ENTITY, REMOVE_CONSTRAINT_ISLANDS, REQUEST_MERGE, ENTITY_ADDED]),
    site(0x30_e4b0, 303, 0x79fc_d96b_14b8_4dec, add_phantom,
        &[0x30_e4e9, 0x30_e4fd, 0x30_e521, 0x30_e546, 0x30_e574, 0x30_e59c, 0x30_e5b5,
          0x30_e5c9],
        &[STACK_ARRAY, PAIRS_SORT, PAIRS_UPDATE, ARRAY_GROW, PHANTOM_ADDED, STACK_ARRAY_END]),
    site(0x30_e5e0, 305, 0xb774_4724_ff1a_ef9d, remove_phantom,
        &[0x30_e60d, 0x30_e638, 0x30_e64b, 0x30_e679, 0x30_e680, 0x30_e69b, 0x30_e6b2,
          0x30_e6fd],
        &[STACK_ARRAY, PAIRS_SORT, PAIRS_UPDATE, PHANTOM_REMOVED, RELEASE_REFERENCE,
          STACK_ARRAY_END]),
    site(0x30_f2d0, 109, 0x0ff1_365f_801c_d5bf, add_entity, &[0x30_f319, 0x30_f321, 0x30_f332],
        &[ADD_ISLAND, ADD_BROADPHASE, ENTITY_LISTENERS]),
    site(0x31_0a70, 1627, 0x711c_25ac_430d_cfe6, world_destructor,
        &[0x31_0aac, 0x31_0ad0, 0x31_0af7, 0x31_0b18, 0x31_0b49, 0x31_0b60, 0x31_0b81,
          0x31_0b94, 0x31_0bab, 0x31_0bcb, 0x31_0be0, 0x31_0bfe, 0x31_0c17, 0x31_0c2e,
          0x31_0c45, 0x31_0c5e, 0x31_0c77, 0x31_0c9a, 0x31_0cae, 0x31_0cca, 0x31_0cde,
          0x31_0cef, 0x31_0d02, 0x31_0d11, 0x31_0d27, 0x31_0d3b, 0x31_0d54, 0x31_0d6a,
          0x31_0d79, 0x31_0da5, 0x31_0dd1, 0x31_0dfd, 0x31_0e29, 0x31_0e55, 0x31_0e81,
          0x31_0ead, 0x31_0ed9, 0x31_0f05, 0x31_0f31, 0x31_0f5a, 0x31_0f80, 0x31_0fa6,
          0x31_0fcc, 0x31_0ff2, 0x31_1018, 0x31_103e, 0x31_1064, 0x31_1089, 0x31_10b4],
        &[PENDING_REMOVES, REMOVE_PHANTOM, REMOVE_ENTITY, RELEASE_REFERENCE, RELEASE_ENTITY,
          WORLD_DELETED, PAIRS_END, FREE_SIZED]),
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
            .map_err(|_| anyhow::anyhow!("unknown world state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate world state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected world state method at {entry:#x}"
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

// A pending x87 exception travels as a zero-length fetch at the instruction,
// which no access makes, until the memory guard is released.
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
    match fault.reason {
        PENDING => {
            cpu.eip = pc;
            Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                pc,
                saved_eip: pc,
                exception: GuestException::FpError {
                    status: cpu.x87.status,
                },
                backtrace: ctx.backtrace(pc),
            })))
        }
        UNMODELLED => {
            cpu.eip = pc;
            Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })))
        }
        _ => step,
    }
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

    /// The stack word at `esp + offset`.
    fn arg(&self, offset: u32) -> Fault<u32> {
        self.r32(self.sp(offset))
    }

    fn set_arg(&mut self, offset: u32, v: u32) -> Fault {
        self.w32(self.sp(offset), v)
    }

    fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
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

    // Integer flags.

    fn logic(&mut self, v: u32) -> u32 {
        logic_flags(self.c, v);
        v
    }

    /// `test`, `and` or `or` of a byte.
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

    /// `shl` by two or three.
    fn shl(&mut self, a: u32, n: u32) -> u32 {
        let r = a << n;
        self.logic(r);
        self.c.eflags |= a >> (32 - n) & 1;
        self.c.eflags_defined &= !0x800;
        r
    }

    /// `jle` after a compare.
    fn not_greater(&self) -> bool {
        let f = self.c.eflags;
        f & 0x40 != 0 || (f >> 7 ^ f >> 11) & 1 != 0
    }

    /// `jl` after a compare.
    fn less(&self) -> bool {
        (self.c.eflags >> 7 ^ self.c.eflags >> 11) & 1 != 0
    }

    fn zf(&self) -> bool {
        self.c.eflags & 0x40 != 0
    }

    fn sf(&self) -> bool {
        self.c.eflags & 0x80 != 0
    }

    /// `inc dword [at]`.
    fn inc_word(&mut self, at: u32) -> Fault {
        let v = self.r32(at)?;
        self.w32(at, v.wrapping_add(1))?;
        inc_flags(self.c, v);
        Ok(())
    }

    /// `inc word [at]`.
    fn inc_half(&mut self, at: u32) -> Fault {
        let old = self.r16(at)?;
        let new = old.wrapping_add(1) & 0xffff;
        self.w16(at, new)?;
        let (carry, defined) = (self.c.eflags & 1, self.c.eflags_defined & 1);
        logic_flags(self.c, new as u16 as i16 as u32);
        self.c.eflags |= u32::from(old & 0xf == 0xf) << 4 | u32::from(old == 0x7fff) << 11;
        self.c.eflags_defined |= 0x10;
        self.c.eflags = self.c.eflags & !1 | carry;
        self.c.eflags_defined = self.c.eflags_defined & !1 | defined;
        Ok(())
    }

    /// `dec word [at]`; every caller compares the half next, which sets
    /// all the flags.
    fn dec_half(&mut self, at: u32) -> Fault {
        let new = self.r16(at)?.wrapping_sub(1);
        self.w16(at, new)
    }

    // x87 and XMM.

    /// The retail instruction `bytes` at `pc`, its memory operand at
    /// `operand`, with its last-instruction record.
    fn x87(&mut self, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
        // Every instruction here but `fnstsw` waits: check ES before memory.
        if self.c.x87.status & SW_ES != 0 && bytes != [0xdf, 0xe0] {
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
        self.c.eax = after.eax;
        self.c.x87 = after.x87;
        self.c.eflags = after.eflags;
        self.c.eflags_defined = after.eflags_defined;
        if bytes == [0xdf, 0xe0] {
            return Ok(());
        }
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

    /// `movaps xmm0, [from]; movaps [to], xmm0`.
    fn move_vector(&mut self, from: u32, to: u32) -> Fault {
        let mut v = [0; 16];
        self.m.read_bytes(from, &mut v, 16)?;
        self.c.xmm[0] = v;
        self.m.write_bytes(to, &v, 16)
    }

    // Shared shapes.

    /// `mov edx, [from]; mov [to], edx`.
    fn via_edx(&mut self, from: u32, to: u32) -> Fault {
        self.c.edx = self.r32(from)?;
        self.w32(to, self.c.edx)
    }

    /// `mov dl, [from]; mov [to], dl`.
    fn via_dl(&mut self, from: u32, to: u32) -> Fault {
        let v = self.r8(from)?;
        self.c.edx = self.c.edx & !0xff | v;
        self.w8(to, v)
    }

    /// Whether the array at `array` is full: capacity in `ecx`, size in `eax`.
    fn full(&mut self, array: u32) -> Fault<bool> {
        self.c.ecx = self.r32(array.wrapping_add(8))?;
        self.c.eax = self.r32(array.wrapping_add(4))?;
        self.c.ecx = self.and(self.c.ecx, 0x7fff_ffff);
        self.cmp(self.c.eax, self.c.ecx);
        Ok(self.zf())
    }

    /// `push 4; push array; call grow`.
    fn grow(&mut self, array: u32, resume: u32) -> Step {
        self.push_all(&[4, array])?;
        self.call(ARRAY_GROW, resume)
    }
}

/// One reference dropped from the object in a register, as the setup and
/// teardown bodies inline it.
struct Release {
    object: u32,
    /// The return addresses of the reference test and of the destructor.
    tested: u32,
    destroyed: u32,
}

impl Release {
    /// `dec word [obj+6]; cmp word [obj+6], zero`; true when the object is
    /// now unreferenced and the test is called.
    fn start(&self, s: &mut Op, zero: u32) -> Fault<Option<TransferAbi>> {
        let count = self.object.wrapping_add(6);
        s.dec_half(count)?;
        let left = s.r16(count)?;
        s.cmp16(left, zero);
        if !s.zf() {
            return Ok(None);
        }
        s.push(self.object)?;
        s.call(RELEASE_REFERENCE, self.tested).map(Some)
    }

    /// `add esp, 4; test al, al`: whether the object is kept.
    fn kept(&self, s: &mut Op) -> bool {
        s.c.esp = s.add(s.c.esp, 4);
        s.logic8(s.c.eax);
        !s.zf()
    }

    /// Call the destructor, `table` being the register retail loads, with
    /// `flag` on the stack.
    fn destroy(&self, s: &mut Op, table: u32, flag: u32) -> Step {
        s.push(flag)?;
        s.c.ecx = self.object;
        s.virtual_call(table, 0, self.destroyed)
    }
}

// ---- 30c110, 30c130, 30c150: frees ----

/// Free an object whose size is its `+4` half, class `class`.
fn free_sized(s: &mut Op, class: u32, resume: u32) -> Step {
    s.c.eax = s.arg(4)?;
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.push(s.c.esi)?;
    s.c.esi = s.r16(s.c.eax.wrapping_add(4))?;
    s.push_all(&[class, s.c.esi, s.c.eax])?;
    s.virtual_call(s.c.edx, 0x14, resume)
}

fn free_sized_done(s: &mut Op) -> Step {
    s.c.esi = s.pop()?;
    s.ret(0)
}

fn free_shape(s: &mut Op, pc: u32) -> Step {
    if pc == 0x30_c128 {
        return free_sized_done(s);
    }
    free_sized(s, 0x2d, 0x30_c128)
}

fn free_listener(s: &mut Op, pc: u32) -> Step {
    if pc == 0x30_c168 {
        return free_sized_done(s);
    }
    free_sized(s, 0x28, 0x30_c168)
}

fn free_solver(s: &mut Op, pc: u32) -> Step {
    if pc == 0x30_c147 {
        return s.ret(0);
    }
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.arg(4)?;
    s.c.eax = s.r32(s.c.ecx)?;
    s.push_all(&[0x22, 0x104, s.c.edx])?;
    s.virtual_call(s.c.eax, 0x14, 0x30_c147)
}

// ---- 30c200 and 30c330: the construction info ----

fn get_cinfo(s: &mut Op, _: u32) -> Step {
    let world = s.c.ecx;
    let w = |offset: u32| world.wrapping_add(offset);
    let mut v = [0; 16];
    s.m.read_bytes(w(0xe0), &mut v, 16)?;
    s.c.xmm[0] = v;
    s.c.eax = s.arg(4)?;
    let info = s.c.eax;
    let i = |offset: u32| info.wrapping_add(offset);
    s.m.write_bytes(info, &s.c.xmm[0], 16)?;
    s.via_dl(w(0x23c), i(0x10))?;
    s.move_vector(w(0x210), i(0x20))?;
    s.move_vector(w(0x220), i(0x30))?;
    for (from, to) in [
        (0x234, 0x14),
        (0x230, 0x40),
        (0x164, 0x44),
        (0x168, 0x48),
        (0x17c, 0x4c),
    ] {
        s.via_edx(w(from), i(to))?;
    }
    // The broadphase's cinfo, reached from `+0xcc` each time.
    let broadphase = |s: &mut Op, path: &[u32]| -> Fault<u32> {
        s.c.edx = s.r32(w(0xcc))?;
        for &offset in path {
            s.c.edx = s.r32(s.c.edx.wrapping_add(offset))?;
        }
        Ok(s.c.edx)
    };
    let p = broadphase(s, &[])?;
    s.via_edx(p.wrapping_add(8), i(0x60))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_edx(p.wrapping_add(4), i(0x68))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_edx(p.wrapping_add(8), i(0x6c))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_edx(p.wrapping_add(0x0c), i(0x70))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_dl(p, i(0x64))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_dl(p.wrapping_add(0x14), i(0x78))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_edx(p.wrapping_add(0x18), i(0x7c))?;
    let p = broadphase(s, &[0x0c])?;
    s.via_edx(p.wrapping_add(0x1c), i(0x80))?;
    s.via_dl(w(0x23e), i(0x50))?;
    s.via_dl(w(0x23f), i(0x51))?;
    s.via_edx(w(0x244), i(0x54))?;
    s.x87m(0x30_c2ec, &[0xd9, 0x81, 0x48, 2, 0, 0], w(0x248))?;
    s.x87m(0x30_c2f2, &[0xd8, 0xb1, 0x44, 2, 0, 0], w(0x244))?;
    s.x87m(0x30_c2f8, &[0xd9, 0x58, 0x58], i(0x58))?;
    s.via_edx(w(0x24c), i(0x5c))?;
    s.via_dl(w(0x23d), i(0x84))?;
    s.via_edx(w(0x30), i(0x88))?;
    s.c.ecx = s.r32(w(0x34))?;
    s.w32(i(0x8c), s.c.ecx)?;
    s.ret(4)
}

fn set_cinfo(s: &mut Op, _: u32) -> Step {
    let world = s.c.ecx;
    let w = |offset: u32| world.wrapping_add(offset);
    s.c.eax = s.arg(4)?;
    let info = s.c.eax;
    let i = |offset: u32| info.wrapping_add(offset);
    s.move_vector(info, w(0xe0))?;
    s.via_edx(i(0x44), w(0x164))?;
    s.via_edx(i(0x48), w(0x168))?;
    s.x87m(0x30_c350, &[0xd9, 0x40, 0x44], i(0x44))?;
    s.x87m(0x30_c353, &[0xd8, 0x0d, 0xbc, 0xdb, 0x45, 0], HALF)?;
    s.x87m(0x30_c359, &[0xd9, 0x99, 0x6c, 1, 0, 0], w(0x16c))?;
    s.via_edx(i(0x4c), w(0x17c))?;
    s.x87m(0x30_c368, &[0xdb, 0x40, 0x4c], i(0x4c))?;
    s.x87m(0x30_c36b, &[0xd8, 0x3d, 0xc0, 0xdb, 0x45, 0], ONE)?;
    s.x87m(0x30_c371, &[0xd9, 0x91, 0x80, 1, 0, 0], w(0x180))?;
    s.x87m(0x30_c377, &[0xd9, 0x99, 0xac, 1, 0, 0], w(0x1ac))?;
    s.via_edx(w(0x178), w(0x1a8))?;
    s.via_edx(i(0x88), w(0x30))?;
    s.c.eax = s.r32(i(0x8c))?;
    s.w32(w(0x34), s.c.eax)?;
    s.ret(4)
}

// ---- 30c4d0 and 30c760 ----

fn contact_point_added(s: &mut Op, _: u32) -> Step {
    s.c.edx = s.arg(4)?;
    s.c.eax = s.r32(s.c.edx.wrapping_add(0x14))?;
    s.x87m(0x30_c4d7, &[0xd9, 0x40, 0x0c], s.c.eax.wrapping_add(0x0c))?;
    s.x87m(0x30_c4da, &[0xd8, 0x59, 0x08], s.c.ecx.wrapping_add(8))?;
    s.x87(0x30_c4dd, &[0xdf, 0xe0], None)?;
    s.logic8(s.c.eax >> 8 & 5);
    if s.c.eflags & 4 == 0 {
        s.w32(s.c.ecx.wrapping_add(4), 0)?;
        s.w32(s.c.edx.wrapping_add(0x20), 1)?;
    }
    s.ret(4)
}

fn init_filters(s: &mut Op, _: u32) -> Step {
    s.w32(s.c.ecx.wrapping_add(8), 0x45_2c30)?;
    s.w32(s.c.ecx, 0x45_2c30)?;
    s.ret(0)
}

// ---- 30c770: the collision filter factories ----

/// Ask the manager for `bytes` of class `class`.
fn allocate(s: &mut Op, table: u32, bytes: u32, class: u32, resume: u32) -> Step {
    s.push_all(&[class, bytes])?;
    s.virtual_call(table, 0x10, resume)
}

fn setup_factories(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_c79f => {
            s.w16(s.c.eax.wrapping_add(4), s.c.ebp)?;
            s.set_arg(0x10, s.c.eax)?;
            s.push(s.c.ebx)?;
            s.c.ecx = s.c.eax;
            s.set_arg(0x20, 0)?;
            s.call(NEW_CONSTRAINT_FACTORY, 0x30_c7b7)
        }
        0x30_c7b7 => {
            s.c.ecx = s.r32(MEMORY)?;
            s.c.edx = s.r32(s.c.ecx)?;
            s.push(0x1d)?;
            s.c.esi = s.or(s.c.esi, u32::MAX);
            s.push(s.c.ebp)?;
            s.c.edi = s.c.eax;
            s.set_arg(0x24, s.c.esi)?;
            s.virtual_call(s.c.edx, 0x10, 0x30_c7ce)
        }
        0x30_c7ce => {
            s.w16(s.c.eax.wrapping_add(4), s.c.ebp)?;
            s.set_arg(0x10, s.c.eax)?;
            s.push(s.c.ebx)?;
            s.c.ecx = s.c.eax;
            s.set_arg(0x20, 1)?;
            s.call(NEW_AGENT_FACTORY, 0x30_c7e6)
        }
        0x30_c7e6 => {
            s.c.ecx = s.r32(MEMORY)?;
            s.push(4)?;
            s.c.ebp = s.c.eax;
            s.c.eax = s.r32(s.c.ecx)?;
            s.push(0x10)?;
            s.set_arg(0x24, s.c.esi)?;
            s.virtual_call(s.c.eax, 0x10, 0x30_c7fb)
        }
        0x30_c7fb => {
            s.c.esi = s.c.eax;
            let filter = s.c.esi;
            s.w16(filter.wrapping_add(4), 0x10)?;
            s.w16(filter.wrapping_add(6), 1)?;
            s.w32(filter, 0x41_38b8)?;
            s.w32(filter.wrapping_add(8), 0x41_3894)?;
            s.c.ebx = s.r32(s.c.ebx.wrapping_add(0xc8))?;
            add_filter(s, 1, 0x30_c826)
        }
        0x30_c826 => add_filter(s, 2, 0x30_c830),
        0x30_c830 => add_filter(s, 3, 0x30_c83a),
        0x30_c83a => {
            let object = s.c.edi;
            release_factory(s, object, 0x30_c84b, 0x30_c862, release_second)
        }
        0x30_c84b => {
            let object = s.c.edi;
            released(s, object, false, 0x30_c862, release_second)
        }
        0x30_c862 => release_second(s),
        0x30_c873 => {
            let object = s.c.ebp;
            released(s, object, true, 0x30_c88b, release_third)
        }
        0x30_c88b => release_third(s),
        0x30_c89c => {
            let release = Release {
                object: s.c.esi,
                tested: 0x30_c89c,
                destroyed: 0x30_c8c4,
            };
            if release.kept(s) {
                s.c.edi = s.pop()?;
                s.w16(s.c.esi.wrapping_add(6), 1)?;
                return factories_end(s, false);
            }
            let table = s.r32(s.c.esi)?;
            s.c.edx = table;
            release.destroy(s, table, 1)
        }
        0x30_c8c4 => {
            s.c.ecx = s.arg(0x14)?;
            s.c.edi = s.pop()?;
            factories_end(s, true)
        }
        _ => {
            s.link(0x37_52a6)?;
            s.push_all(&[s.c.ecx, s.c.ebx, s.c.ebp, s.c.esi, s.c.edi])?;
            s.c.ebx = s.c.ecx;
            s.c.ecx = s.r32(MEMORY)?;
            s.c.eax = s.r32(s.c.ecx)?;
            s.push(0x1d)?;
            s.c.ebp = 0x0c;
            s.push(s.c.ebp)?;
            s.virtual_call(s.c.eax, 0x10, 0x30_c79f)
        }
    }
}

/// Set the factory for `kind`: `edi`, `ebp` or `esi`.
fn add_filter(s: &mut Op, kind: u32, resume: u32) -> Step {
    let factory = match kind {
        1 => s.c.edi,
        2 => s.c.ebp,
        _ => s.c.esi,
    };
    s.push_all(&[kind, factory])?;
    s.c.ecx = s.c.ebx;
    s.call(ADD_FILTER, resume)
}

fn release_factory(
    s: &mut Op,
    object: u32,
    tested: u32,
    destroyed: u32,
    next: fn(&mut Op) -> Step,
) -> Step {
    let release = Release {
        object,
        tested,
        destroyed,
    };
    match release.start(s, 0)? {
        Some(call) => Ok(call),
        None => next(s),
    }
}

/// After the reference test of one of the first two factories.
fn released(
    s: &mut Op,
    object: u32,
    second: bool,
    destroyed: u32,
    next: fn(&mut Op) -> Step,
) -> Step {
    let release = Release {
        object,
        tested: 0,
        destroyed,
    };
    if release.kept(s) {
        s.w16(object.wrapping_add(6), 1)?;
        return next(s);
    }
    if second {
        let table = s.r32(object)?;
        s.c.eax = table;
        release.destroy(s, table, 1)
    } else {
        let table = s.r32(object)?;
        s.c.edx = table;
        release.destroy(s, table, 1)
    }
}

fn release_second(s: &mut Op) -> Step {
    let object = s.c.ebp;
    release_factory(s, object, 0x30_c873, 0x30_c88b, release_third)
}

fn release_third(s: &mut Op) -> Step {
    let object = s.c.esi;
    release_factory(s, object, 0x30_c89c, 0x30_c8c4, |s| {
        s.c.ecx = s.arg(0x14)?;
        s.c.edi = s.pop()?;
        factories_end(s, true)
    })
}

/// The epilogue after `edi` is restored; the kept path reloads the head late.
fn factories_end(s: &mut Op, head_loaded: bool) -> Step {
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    if !head_loaded {
        s.c.ecx = s.arg(4)?;
    }
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x10);
    s.ret(0)
}

// ---- 30c8e0: put an entity into a simulation island ----

fn add_entity_island(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_c931 => new_island(s, 0, 0x30_c94b),
        0x30_c94b => {
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0x0c))?;
            s.c.edi = s.c.eax;
            s.w32(s.c.edi.wrapping_add(0x24), s.c.ecx)?;
            s.push(s.c.ebp)?;
            s.c.ecx = s.c.edi;
            s.set_arg(0x1c, u32::MAX)?;
            s.call(NEW_ISLAND_ADD, 0x30_c963)
        }
        0x30_c963 => {
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x10))?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x0c))?;
            s.c.esi = s.add(s.c.esi, 8);
            s.c.edx = s.and(s.c.edx, 0x7fff_ffff);
            s.cmp(s.c.eax, s.c.edx);
            if s.zf() {
                return s.grow(s.c.esi, 0x30_c97e);
            }
            append_island(s)
        }
        0x30_c97e => {
            s.c.esp = s.add(s.c.esp, 8);
            append_island(s)
        }
        0x30_c9ba => new_island(s, 1, 0x30_c9d4),
        0x30_c9d4 => {
            s.c.ebx = s.c.eax;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x0c))?;
            s.c.edi = s.c.esi.wrapping_add(8);
            s.w32(s.c.ebx.wrapping_add(0x24), s.c.eax)?;
            s.c.ecx = s.r32(s.c.edi.wrapping_add(8))?;
            s.c.eax = s.r32(s.c.edi.wrapping_add(4))?;
            s.c.ecx = s.and(s.c.ecx, 0x7fff_ffff);
            s.cmp(s.c.eax, s.c.ecx);
            s.set_arg(0x18, u32::MAX)?;
            if s.zf() {
                return s.grow(s.c.edi, 0x30_c9ff);
            }
            append_fixed(s)
        }
        0x30_c9ff => {
            s.c.esp = s.add(s.c.esp, 8);
            append_fixed(s)
        }
        0x30_ca18 => {
            s.c.ecx = s.arg(0x10)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.w32(s.head(), s.c.ecx)?;
            s.c.ebx = s.pop()?;
            s.c.esp = s.add(s.c.esp, 0x0c);
            s.ret(4)
        }
        _ => {
            s.c.eax = s.r32(s.head())?;
            s.push_all(&[u32::MAX, 0x37_52c6, s.c.eax])?;
            s.w32(s.head(), s.c.esp)?;
            s.push_all(&[s.c.ebx, s.c.ebp])?;
            s.c.ebp = s.arg(0x18)?;
            let fixed = s.r8(s.c.ebp.wrapping_add(0x40))?;
            s.c.eax = s.c.eax & !0xff | fixed;
            s.logic8(fixed);
            s.push(s.c.esi)?;
            s.c.esi = s.c.ecx;
            s.push(s.c.edi)?;
            s.w32(s.c.ebp.wrapping_add(8), s.c.esi)?;
            if fixed != 0 {
                s.c.ecx = s.r32(s.c.esi.wrapping_add(0x2c))?;
                return join_island(s);
            }
            let split = s.r8(s.c.esi.wrapping_add(0x23c))?;
            s.c.eax = s.c.eax & !0xff | split;
            s.logic8(split);
            if split != 0 {
                return allocate_island(s, false, 0x30_c931);
            }
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x0c))?;
            s.logic(s.c.eax);
            if s.c.eax == 0 {
                return allocate_island(s, true, 0x30_c9ba);
            }
            first_island(s)
        }
    }
}

fn allocate_island(s: &mut Op, edx: bool, resume: u32) -> Step {
    s.c.ecx = s.r32(MEMORY)?;
    let table = s.r32(s.c.ecx)?;
    if edx {
        s.c.edx = table;
    } else {
        s.c.eax = table;
    }
    allocate(s, table, 0xb0, 0x2d, resume)
}

fn new_island(s: &mut Op, state: u32, resume: u32) -> Step {
    s.w16(s.c.eax.wrapping_add(4), 0xb0)?;
    s.set_arg(0x20, s.c.eax)?;
    s.push(s.c.esi)?;
    s.c.ecx = s.c.eax;
    s.set_arg(0x1c, state)?;
    s.call(NEW_ISLAND, resume)
}

fn append_island(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.esi)?;
    s.w32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.edi)?;
    s.inc_word(s.c.esi.wrapping_add(4))?;
    s.c.ecx = s.arg(0x10)?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.c.esp = s.add(s.c.esp, 0x0c);
    s.ret(4)
}

fn append_fixed(s: &mut Op) -> Step {
    s.c.edx = s.r32(s.c.edi.wrapping_add(4))?;
    s.c.eax = s.r32(s.c.edi)?;
    s.w32(s.c.eax.wrapping_add(s.c.edx.wrapping_mul(4)), s.c.ebx)?;
    s.inc_word(s.c.edi.wrapping_add(4))?;
    first_island(s)
}

/// `30ca0d`: the entity joins the first active island.
fn first_island(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(8))?;
    s.c.ecx = s.r32(s.c.ecx)?;
    join_island(s)
}

fn join_island(s: &mut Op) -> Step {
    s.push(s.c.ebp)?;
    s.call(NEW_ISLAND_ADD, 0x30_ca18)
}

// ---- 30cf70: every constraint of the active and inactive islands ----

struct IslandPass {
    islands: u32,
    count: u32,
    cursor: u32,
    index: u32,
    queried: u32,
    grown: u32,
}

const ACTIVE: IslandPass = IslandPass {
    islands: 8,
    count: 0x0c,
    cursor: 0x10,
    index: 0x0c,
    queried: 0x30_cfb7,
    grown: 0x30_cfd8,
};

const INACTIVE: IslandPass = IslandPass {
    islands: 0x14,
    count: 0x18,
    cursor: 0x0c,
    index: 0x10,
    queried: 0x30_d057,
    grown: 0x30_d078,
};

impl IslandPass {
    /// `edi` is the island at the cursor: walk its entities.
    fn island(&self, s: &mut Op) -> Step {
        s.c.edi = s.r32(s.c.eax)?;
        s.c.ecx = s.r32(s.c.edi.wrapping_add(0x5c))?;
        s.c.edi = s.add(s.c.edi, 0x58);
        s.c.ebx = s.zero();
        s.logic(s.c.ecx);
        s.set_arg(0x14, s.c.ecx)?;
        s.set_arg(self.index, s.c.ebx)?;
        if s.not_greater() {
            return self.next_island(s);
        }
        self.entity(s)
    }

    fn entity(&self, s: &mut Op) -> Step {
        s.c.edx = s.r32(s.c.edi)?;
        s.c.ecx = s.r32(s.c.edx.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
        s.c.eax = s.r32(s.c.ecx)?;
        s.c.ebp = s.c.ebx.wrapping_mul(4);
        s.virtual_call(s.c.eax, 0x20, self.queried)
    }

    fn queried(&self, s: &mut Op) -> Step {
        s.cmp(s.c.eax, 0x0b);
        if s.zf() {
            return self.advance(s);
        }
        s.c.ecx = s.r32(s.c.esi.wrapping_add(8))?;
        s.c.ebx = s.r32(s.c.edi)?;
        s.c.eax = s.r32(s.c.esi.wrapping_add(4))?;
        s.c.ecx = s.and(s.c.ecx, 0x7fff_ffff);
        s.c.ebx = s.add(s.c.ebx, s.c.ebp);
        s.cmp(s.c.eax, s.c.ecx);
        if s.zf() {
            return s.grow(s.c.esi, self.grown);
        }
        self.append(s)
    }

    fn append(&self, s: &mut Op) -> Step {
        s.c.ecx = s.r32(s.c.ebx)?;
        s.c.edx = s.r32(s.c.esi.wrapping_add(4))?;
        s.c.eax = s.r32(s.c.esi)?;
        s.c.ebx = s.arg(self.index)?;
        s.w32(s.c.eax.wrapping_add(s.c.edx.wrapping_mul(4)), s.c.ecx)?;
        s.inc_word(s.c.esi.wrapping_add(4))?;
        self.advance(s)
    }

    fn advance(&self, s: &mut Op) -> Step {
        s.c.eax = s.arg(0x14)?;
        s.c.ebx = s.inc(s.c.ebx);
        s.cmp(s.c.ebx, s.c.eax);
        s.set_arg(self.index, s.c.ebx)?;
        if s.less() {
            return self.entity(s);
        }
        s.c.edx = s.arg(0x1c)?;
        s.c.eax = s.arg(self.cursor)?;
        self.next_island(s)
    }

    fn next_island(&self, s: &mut Op) -> Step {
        s.c.ecx = s.r32(s.c.edx.wrapping_add(self.count))?;
        s.c.edi = s.r32(s.c.edx.wrapping_add(self.islands))?;
        s.c.eax = s.add(s.c.eax, 4);
        s.c.ecx = s.c.edi.wrapping_add(s.c.ecx.wrapping_mul(4));
        s.cmp(s.c.eax, s.c.ecx);
        s.set_arg(self.cursor, s.c.eax)?;
        if !s.zf() {
            return self.island(s);
        }
        if self.islands == ACTIVE.islands {
            return inactive_islands(s);
        }
        constraints_end(s)
    }
}

fn inactive_islands(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.edx.wrapping_add(0x14))?;
    s.c.ecx = s.r32(s.c.edx.wrapping_add(0x18))?;
    s.c.ecx = s.c.eax.wrapping_add(s.c.ecx.wrapping_mul(4));
    s.cmp(s.c.eax, s.c.ecx);
    s.set_arg(0x0c, s.c.eax)?;
    if s.zf() {
        return constraints_end(s);
    }
    INACTIVE.island(s)
}

fn constraints_end(s: &mut Op) -> Step {
    s.c.edi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.c.esp = s.add(s.c.esp, 0x0c);
    s.ret(0)
}

fn all_constraints(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_cfb7 => ACTIVE.queried(s),
        0x30_cfd8 => {
            s.c.esp = s.add(s.c.esp, 8);
            ACTIVE.append(s)
        }
        0x30_d057 => INACTIVE.queried(s),
        0x30_d078 => {
            s.c.esp = s.add(s.c.esp, 8);
            INACTIVE.append(s)
        }
        _ => {
            s.c.esp = s.sub(s.c.esp, 0x0c);
            s.c.edx = s.arg(0x10)?;
            s.c.eax = s.r32(s.c.edx.wrapping_add(8))?;
            s.c.ecx = s.r32(s.c.edx.wrapping_add(0x0c))?;
            s.push(s.c.ebx)?;
            s.c.ecx = s.c.eax.wrapping_add(s.c.ecx.wrapping_mul(4));
            s.cmp(s.c.eax, s.c.ecx);
            s.push_all(&[s.c.ebp, s.c.edi])?;
            s.set_arg(0x10, s.c.eax)?;
            if s.zf() {
                return inactive_islands(s);
            }
            ACTIVE.island(s)
        }
    }
}

// ---- 30d480: every object the world owns ----

/// `30d4f5`, `30d580`, `30d5ff`, `30d6a4`: free the copy the append read,
/// its capacity in `esi` and data in `ebx`.
fn free_copy(s: &mut Op, resume: u32) -> Step {
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.esi = s.and(s.c.esi, 0x7fff_ffff);
    s.push(0x12)?;
    s.c.eax = s.c.esi.wrapping_mul(4);
    s.push_all(&[s.c.eax, s.c.ebx])?;
    s.virtual_call(s.c.edx, 0x14, resume)
}

/// Free a stack array whose capacity is in `eax`, its data at `[esp+offset]`
/// once the two words are pushed.
fn free_local(s: &mut Op, offset: u32, resume: u32) -> Step {
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    s.push(0x12)?;
    s.c.eax = s.shl(s.c.eax, 2);
    s.push(s.c.eax)?;
    s.c.eax = s.arg(offset)?;
    s.push(s.c.eax)?;
    s.virtual_call(s.c.edx, 0x14, resume)
}

/// Append the array described at `[esp+offset]` to the output in `edi`, the
/// frame state stored as `state` (a byte when `narrow`).
fn append(s: &mut Op, offset: u32, state: u32, narrow: bool, resume: u32) -> Step {
    s.c.eax = s.r32(s.c.edi.wrapping_add(4))?;
    s.c.ecx = s.sp(offset);
    s.push_all(&[s.c.ecx, s.c.eax])?;
    s.c.ecx = s.c.edi;
    if narrow {
        s.w8(s.sp(0x38), state)?;
    } else {
        s.set_arg(0x38, state)?;
    }
    s.call(ARRAY_APPEND, resume)
}

/// `eax` and `ebx` hold a filled array's size and data: copy them to the
/// descriptor at `data`, `size`, `capacity`, not owning the data.
fn describe(s: &mut Op, size: u32, data: u32, capacity: u32) -> Fault {
    s.set_arg(size, s.c.eax)?;
    s.c.eax = s.or(s.c.eax, 0x8000_0000);
    s.c.esi = s.c.eax;
    s.set_arg(data, s.c.ebx)?;
    s.set_arg(capacity, s.c.esi)
}

/// `test esi, esi` on the copy's capacity, then the frame state byte.
fn test_copy(s: &mut Op, state: u32) -> Fault<bool> {
    s.logic(s.c.esi);
    s.w8(s.sp(0x30), state)?;
    Ok(!s.sf())
}

fn owned_objects(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_d4c1 => {
            s.c.eax = s.arg(0x14)?;
            s.c.ebx = s.arg(0x10)?;
            describe(s, 0x20, 0x1c, 0x24)?;
            s.c.edi = s.arg(0x3c)?;
            append(s, 0x1c, 1, true, 0x30_d4f5)
        }
        0x30_d4f5 => {
            if test_copy(s, 0)? {
                return free_copy(s, 0x30_d51a);
            }
            owned_entity_array(s)
        }
        0x30_d51a => owned_entity_array(s),
        0x30_d545 => owned_phantoms(s),
        0x30_d580 => {
            s.logic(s.c.esi);
            s.set_arg(0x30, u32::MAX)?;
            if !s.sf() {
                return free_copy(s, 0x30_d5a8);
            }
            owned_constraints(s)
        }
        0x30_d5a8 => owned_constraints(s),
        0x30_d5cc => {
            s.c.eax = s.arg(0x18)?;
            s.c.ebx = s.arg(0x14)?;
            s.set_arg(0x24, s.c.eax)?;
            s.c.eax = s.or(s.c.eax, 0x8000_0000);
            s.c.esi = s.c.eax;
            s.c.esp = s.add(s.c.esp, 4);
            s.set_arg(0x1c, s.c.ebx)?;
            s.set_arg(0x24, s.c.esi)?;
            append(s, 0x1c, 4, true, 0x30_d5ff)
        }
        0x30_d5ff => {
            if test_copy(s, 3)? {
                return free_copy(s, 0x30_d624);
            }
            owned_constraint_array(s)
        }
        0x30_d624 => owned_constraint_array(s),
        0x30_d64f => owned_actions(s),
        0x30_d674 => {
            s.c.eax = s.arg(0x20)?;
            s.c.ebx = s.arg(0x1c)?;
            describe(s, 0x14, 0x10, 0x18)?;
            append(s, 0x10, 6, true, 0x30_d6a4)
        }
        0x30_d6a4 => {
            if test_copy(s, 5)? {
                return free_copy(s, 0x30_d6c9);
            }
            owned_action_array(s)
        }
        0x30_d6c9 => owned_action_array(s),
        0x30_d6f4 => owned_filter(s),
        0x30_d716 => {
            s.c.esp = s.add(s.c.esp, 8);
            append_filter(s)
        }
        _ => {
            s.link(0x37_5308)?;
            s.c.esp = s.sub(s.c.esp, 0x18);
            s.push_all(&[s.c.ebx, s.c.ebp])?;
            s.c.eax = s.zero();
            s.push_all(&[s.c.esi, s.c.edi])?;
            s.set_arg(0x10, s.c.eax)?;
            s.set_arg(0x14, s.c.eax)?;
            s.set_arg(0x18, 0x8000_0000)?;
            s.c.ebp = s.arg(0x38)?;
            s.c.esi = s.sp(0x10);
            s.c.edi = s.c.ebp;
            s.set_arg(0x30, s.c.eax)?;
            s.call(ALL_ENTITIES, 0x30_d4c1)
        }
    }
}

fn owned_entity_array(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x18)?;
    s.logic(s.c.eax);
    s.set_arg(0x30, u32::MAX)?;
    if !s.sf() {
        return free_local(s, 0x18, 0x30_d545);
    }
    owned_phantoms(s)
}

fn owned_phantoms(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x124))?;
    s.logic(s.c.eax);
    if s.not_greater() {
        return owned_constraints(s);
    }
    s.c.ebx = s.r32(s.c.ebp.wrapping_add(0x120))?;
    describe(s, 0x20, 0x1c, 0x24)?;
    append(s, 0x1c, 2, false, 0x30_d580)
}

fn owned_constraints(s: &mut Op) -> Step {
    s.c.eax = s.zero();
    s.set_arg(0x10, s.c.eax)?;
    s.set_arg(0x14, s.c.eax)?;
    s.set_arg(0x18, 0x8000_0000)?;
    s.push(s.c.ebp)?;
    s.c.esi = s.sp(0x14);
    s.set_arg(0x34, 3)?;
    s.call(ALL_CONSTRAINTS, 0x30_d5cc)
}

fn owned_constraint_array(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x18)?;
    s.logic(s.c.eax);
    s.set_arg(0x30, u32::MAX)?;
    if !s.sf() {
        return free_local(s, 0x18, 0x30_d64f);
    }
    owned_actions(s)
}

fn owned_actions(s: &mut Op) -> Step {
    s.c.eax = s.zero();
    s.set_arg(0x1c, s.c.eax)?;
    s.set_arg(0x20, s.c.eax)?;
    s.set_arg(0x24, 0x8000_0000)?;
    s.c.ebx = s.sp(0x1c);
    s.c.esi = s.c.ebp;
    s.set_arg(0x30, 5)?;
    s.call(ALL_ACTIONS, 0x30_d674)
}

fn owned_action_array(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x24)?;
    s.logic(s.c.eax);
    s.set_arg(0x30, u32::MAX)?;
    if !s.sf() {
        return free_local(s, 0x24, 0x30_d6f4);
    }
    owned_filter(s)
}

fn owned_filter(s: &mut Op) -> Step {
    s.c.ebp = s.r32(s.c.ebp.wrapping_add(0xd0))?;
    s.logic(s.c.ebp);
    if s.c.ebp == 0 {
        return owned_end(s);
    }
    if s.full(s.c.edi)? {
        return s.grow(s.c.edi, 0x30_d716);
    }
    append_filter(s)
}

fn append_filter(s: &mut Op) -> Step {
    s.c.edx = s.r32(s.c.edi.wrapping_add(4))?;
    s.c.eax = s.r32(s.c.edi)?;
    s.w32(s.c.eax.wrapping_add(s.c.edx.wrapping_mul(4)), s.c.ebp)?;
    s.inc_word(s.c.edi.wrapping_add(4))?;
    owned_end(s)
}

fn owned_end(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x28)?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x24);
    s.ret(0)
}

// ---- 30d740 and 30d7d0: a stack array from the scratch allocator ----

fn stack_array(s: &mut Op, pc: u32) -> Step {
    if pc == 0x30_d791 {
        return stack_array_filled(s);
    }
    s.link(0x37_5328)?;
    s.push_all(&[s.c.ecx, s.c.ebx, s.c.esi])?;
    s.c.esi = s.c.ecx;
    s.c.eax = s.zero();
    s.set_arg(8, s.c.esi)?;
    s.w32(s.c.esi, s.c.eax)?;
    s.w32(s.c.esi.wrapping_add(4), s.c.eax)?;
    s.w32(s.c.esi.wrapping_add(8), 0x8000_0000)?;
    s.c.ebx = s.arg(0x1c)?;
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x0c))?;
    s.set_arg(0x14, s.c.eax)?;
    s.c.eax = s.c.ebx.wrapping_mul(4).wrapping_add(0x0f);
    s.c.eax = s.and(s.c.eax, 0xffff_fff0);
    s.cmp(s.c.eax, s.c.edx);
    if !s.not_greater() {
        s.c.edx = s.r32(s.c.ecx)?;
        s.push(s.c.eax)?;
        return s.virtual_call(s.c.edx, 0x24, 0x30_d791);
    }
    s.push_all(&[s.c.ebp, s.c.edi])?;
    s.c.edi = s.r32(s.c.ecx.wrapping_add(8))?;
    s.c.ebp = s.c.edi.wrapping_add(s.c.eax);
    s.c.edx = s.sub(s.c.edx, s.c.eax);
    s.c.eax = s.c.edi;
    s.c.edi = s.pop()?;
    s.w32(s.c.ecx.wrapping_add(8), s.c.ebp)?;
    s.w32(s.c.ecx.wrapping_add(0x0c), s.c.edx)?;
    s.c.ebp = s.pop()?;
    stack_array_filled(s)
}

fn stack_array_filled(s: &mut Op) -> Step {
    s.c.ecx = s.c.ebx;
    s.w32(s.c.esi, s.c.eax)?;
    s.c.ecx = s.or(s.c.ecx, 0x8000_0000);
    s.w32(s.c.esi.wrapping_add(0x0c), s.c.eax)?;
    s.w32(s.c.esi.wrapping_add(8), s.c.ecx)?;
    s.c.ecx = s.arg(0x0c)?;
    s.w32(s.c.esi.wrapping_add(0x10), s.c.ebx)?;
    s.c.eax = s.c.esi;
    s.c.esi = s.pop()?;
    s.c.ebx = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x10);
    s.ret(4)
}

fn stack_array_end(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_d820 => stack_block_returned(s),
        0x30_d85a => stack_end(s),
        _ => {
            s.link(0x37_5328)?;
            s.push_all(&[s.c.ecx, s.c.esi])?;
            s.c.esi = s.c.ecx;
            s.push(s.c.edi)?;
            s.set_arg(8, s.c.esi)?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x10))?;
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x0c))?;
            s.c.ecx = s.r32(MEMORY)?;
            s.c.eax = s.c.eax.wrapping_mul(4).wrapping_add(0x0f);
            s.c.eax = s.and(s.c.eax, 0xffff_fff0);
            s.set_arg(0x14, 0)?;
            if !s.zf() {
                s.c.edi = s.r32(s.c.ecx.wrapping_add(0x14))?;
                s.cmp(s.c.edx, s.c.edi);
                let mut block = s.zf();
                if !block {
                    s.logic(s.c.edi);
                    block = s.zf();
                }
                if block {
                    s.c.edi = s.r32(s.c.ecx)?;
                    s.push_all(&[s.c.eax, s.c.edx])?;
                    return s.virtual_call(s.c.edi, 0x28, 0x30_d820);
                }
            }
            s.c.edi = s.r32(s.c.ecx.wrapping_add(8))?;
            s.c.edx = s.r32(s.c.ecx.wrapping_add(0x0c))?;
            s.c.edi = s.sub(s.c.edi, s.c.eax);
            s.c.edx = s.add(s.c.edx, s.c.eax);
            s.w32(s.c.ecx.wrapping_add(8), s.c.edi)?;
            s.w32(s.c.ecx.wrapping_add(0x0c), s.c.edx)?;
            stack_block_returned(s)
        }
    }
}

fn stack_block_returned(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(8))?;
    s.logic(s.c.eax);
    s.set_arg(0x14, u32::MAX)?;
    if !s.sf() {
        s.c.ecx = s.r32(MEMORY)?;
        s.c.edx = s.r32(s.c.ecx)?;
        s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
        s.push(0x12)?;
        s.c.eax = s.shl(s.c.eax, 2);
        s.push(s.c.eax)?;
        s.c.eax = s.r32(s.c.esi)?;
        s.push(s.c.eax)?;
        return s.virtual_call(s.c.edx, 0x14, 0x30_d85a);
    }
    stack_end(s)
}

fn stack_end(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x0c)?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x10);
    s.ret(0)
}

// ---- 30dce0: a phantom's collision filter changed ----

/// The aligned frame of the broadphase bodies.
fn frame(s: &mut Op, handler: u32, locals: u32) -> Fault {
    s.push(s.c.ebp)?;
    s.c.ebp = s.c.esp;
    s.c.esp = s.and(s.c.esp, 0xffff_fff0);
    s.link(handler)?;
    s.c.esp = s.sub(s.c.esp, locals);
    Ok(())
}

/// Restore `ebx`, `esp` and `ebp` after the head, and return.
fn leave_frame(s: &mut Op, cleanup: u32) -> Step {
    s.w32(s.head(), s.c.ecx)?;
    s.c.ebx = s.pop()?;
    s.c.esp = s.c.ebp;
    s.c.ebp = s.pop()?;
    s.ret(cleanup)
}

/// The linked-pair pointer `p - 0x10`, zero for null.
fn owner(s: &mut Op) -> u32 {
    let p = s.c.eax;
    s.logic(p);
    if p == 0 {
        s.zero()
    } else {
        p.wrapping_sub(0x10)
    }
}

/// `30dd74`: the next pair from the query.
fn pair(s: &mut Op) -> Step {
    s.c.edi = s.c.esi.wrapping_add(0x0c);
    s.logic(s.c.edi);
    s.c.eax = if s.c.edi == 0 {
        s.zero()
    } else {
        s.c.edi.wrapping_add(0x10)
    };
    s.c.edx = s.arg(0x3c)?;
    s.c.ecx = s.shl(s.c.ecx, 3);
    s.cmp(
        s.r32(s.c.ecx.wrapping_add(s.c.edx).wrapping_add(4))?,
        s.c.eax,
    );
    s.set_arg(0x1c, s.c.ecx)?;
    if s.zf() {
        return next_pair(s);
    }
    s.c.eax = s.r32(s.c.ecx.wrapping_add(s.c.edx).wrapping_add(4))?;
    s.c.edx = owner(s);
    s.c.eax = s.r32(s.c.ebx.wrapping_add(0xd0))?;
    s.push(s.c.edx)?;
    s.c.ecx = s.c.eax.wrapping_add(8);
    s.c.eax = s.r32(s.c.ecx)?;
    s.push(s.c.edi)?;
    s.c.edx = s.sp(0x23);
    s.push(s.c.edx)?;
    s.virtual_call(s.c.eax, 0, 0x30_ddba)
}

fn filtered_pair(s: &mut Op) -> Step {
    let filtered = s.r8(s.c.eax)?;
    s.c.ecx = s.c.ecx & !0xff | filtered;
    s.c.eax = s.arg(0x3c)?;
    s.logic8(filtered);
    s.c.ecx = s.arg(0x1c)?;
    s.c.eax = s.r32(s.c.ecx.wrapping_add(s.c.eax).wrapping_add(4))?;
    s.c.edi = owner(s);
    // The kept list is at `[esp+0x30]`, the removed one at `[esp+0x24]`.
    let (list, grown) = if filtered != 0 {
        (0x30, 0x30_ddf5)
    } else {
        (0x24, 0x30_de32)
    };
    s.c.edx = s.arg(list + 8)?;
    s.c.eax = s.arg(list + 4)?;
    s.c.edx = s.and(s.c.edx, 0x7fff_ffff);
    s.cmp(s.c.eax, s.c.edx);
    if s.zf() {
        s.c.eax = s.sp(list);
        return s.grow(s.c.eax, grown);
    }
    collect(s, list)
}

fn collect(s: &mut Op, list: u32) -> Step {
    s.c.edx = s.arg(list + 4)?;
    s.c.ecx = s.arg(list)?;
    s.w32(s.c.ecx.wrapping_add(s.c.edx.wrapping_mul(4)), s.c.edi)?;
    s.inc_word(s.sp(list + 4))?;
    next_pair(s)
}

fn next_pair(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x20)?;
    s.c.eax = s.arg(0x40)?;
    s.c.ecx = s.inc(s.c.ecx);
    s.cmp(s.c.ecx, s.c.eax);
    s.set_arg(0x20, s.c.ecx)?;
    if s.less() {
        return pair(s);
    }
    s.c.eax = s.arg(0x28)?;
    s.c.edi = s.zero();
    s.logic(s.c.eax);
    if s.zf() {
        return filter_update(s);
    }
    if s.not_greater() {
        s.c.edi = s.zero();
        return filter_update(s);
    }
    removed(s)
}

fn removed(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x24)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(s.c.edi.wrapping_mul(4)))?;
    s.c.eax = s.r32(s.c.esi)?;
    s.push(s.c.edx)?;
    s.c.ecx = s.c.esi;
    s.virtual_call(s.c.eax, 0x20, 0x30_de74)
}

fn next_removed(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x28)?;
    s.c.edi = s.inc(s.c.edi);
    s.cmp(s.c.edi, s.c.eax);
    if s.less() {
        return removed(s);
    }
    s.c.edi = s.zero();
    filter_update(s)
}

/// `30de9a`.
fn filter_update(s: &mut Op) -> Step {
    let flag = s.r8(s.c.ebp.wrapping_add(0x0c))?;
    s.c.eax = s.c.eax & !0xff | flag;
    s.logic8(flag);
    if flag != 0 {
        s.c.eax = s.r32(s.c.esi)?;
        s.c.ecx = s.c.esi;
        return s.virtual_call(s.c.eax, 0x24, 0x30_dea8);
    }
    added_pairs(s)
}

fn added_pairs(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x34)?;
    s.cmp(s.c.eax, s.c.edi);
    if s.zf() {
        return free_removed(s);
    }
    s.logic(s.c.eax);
    if s.not_greater() {
        return free_removed(s);
    }
    s.c.ebx = 2;
    added(s)
}

/// Push a `true` by value: `push ecx; mov reg, esp; mov byte [reg], 1`.
fn push_true(s: &mut Op) -> Fault {
    s.push(s.c.ecx)?;
    s.w8(s.c.esp, 1)
}

fn added(s: &mut Op) -> Step {
    push_true(s)?;
    s.c.eax = s.arg(0x34)?;
    s.c.ecx = s.r32(s.c.eax.wrapping_add(s.c.edi.wrapping_mul(4)))?;
    s.c.edx = s.r32(s.c.esi)?;
    s.set_arg(0x24, s.c.esp)?;
    s.push(s.c.ecx)?;
    s.c.ecx = s.c.esi;
    s.virtual_call(s.c.edx, 0x1c, 0x30_ded9)
}

fn next_added(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x34)?;
    s.c.edi = s.inc(s.c.edi);
    s.cmp(s.c.edi, s.c.eax);
    if s.less() {
        return added(s);
    }
    free_removed(s)
}

fn free_removed(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x2c)?;
    s.logic(s.c.eax);
    s.w8(s.sp(0x7c), 1)?;
    if !s.sf() {
        return free_local(s, 0x2c, 0x30_df2e);
    }
    free_added(s)
}

fn free_added(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x38)?;
    s.logic(s.c.eax);
    s.w8(s.sp(0x7c), 0)?;
    if !s.sf() {
        return free_local(s, 0x38, 0x30_df56);
    }
    query_end(s)
}

fn query_end(s: &mut Op) -> Step {
    s.c.ecx = s.sp(0x3c);
    s.set_arg(0x7c, u32::MAX)?;
    s.call(STACK_ARRAY_END, 0x30_df67)
}

fn refilter_phantom(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_dd13 => {
            s.c.esi = s.r32(s.c.ebp.wrapping_add(8))?;
            s.c.edx = s.r32(s.c.esi)?;
            s.c.eax = s.sp(0x50);
            s.c.edi = s.zero();
            s.push(s.c.eax)?;
            s.c.ecx = s.c.esi;
            s.set_arg(0x80, s.c.edi)?;
            s.virtual_call(s.c.edx, 0x18, 0x30_dd2b)
        }
        0x30_dd2b => {
            s.c.ecx = s.r32(s.c.ebx.wrapping_add(0xc4))?;
            s.c.edx = s.r32(s.c.ecx)?;
            s.c.eax = s.sp(0x3c);
            s.push(s.c.eax)?;
            s.c.eax = s.sp(0x54);
            s.push(s.c.eax)?;
            s.virtual_call(s.c.edx, 0x24, 0x30_dd40)
        }
        0x30_dd40 => {
            s.c.eax = 0x8000_0000;
            s.set_arg(0x30, s.c.edi)?;
            s.set_arg(0x34, s.c.edi)?;
            s.set_arg(0x38, s.c.eax)?;
            s.set_arg(0x24, s.c.edi)?;
            s.set_arg(0x28, s.c.edi)?;
            s.set_arg(0x2c, s.c.eax)?;
            s.c.eax = s.arg(0x40)?;
            s.c.ecx = s.zero();
            s.cmp(s.c.eax, s.c.edi);
            s.w8(s.sp(0x7c), 2)?;
            s.set_arg(0x20, s.c.ecx)?;
            if s.not_greater() {
                return filter_update(s);
            }
            pair(s)
        }
        0x30_ddba => filtered_pair(s),
        0x30_ddf5 => {
            s.c.esp = s.add(s.c.esp, 8);
            collect(s, 0x30)
        }
        0x30_de32 => {
            s.c.esp = s.add(s.c.esp, 8);
            collect(s, 0x24)
        }
        0x30_de74 => {
            s.c.eax = s.arg(0x24)?;
            s.c.eax = s.r32(s.c.eax.wrapping_add(s.c.edi.wrapping_mul(4)))?;
            s.cmp(s.r32(s.c.eax.wrapping_add(0x18))?, 2);
            if !s.zf() {
                return next_removed(s);
            }
            s.c.eax = s.r32(s.c.eax.wrapping_add(0x20))?;
            s.c.edx = s.r32(s.c.eax)?;
            s.c.ecx = s.c.esi.wrapping_add(0x0c);
            s.push(s.c.ecx)?;
            s.c.ecx = s.c.eax;
            s.virtual_call(s.c.edx, 0x20, 0x30_de8f)
        }
        0x30_de8f => next_removed(s),
        0x30_dea8 => added_pairs(s),
        0x30_ded9 => {
            s.c.edx = s.arg(0x30)?;
            s.c.eax = s.r32(s.c.edx.wrapping_add(s.c.edi.wrapping_mul(4)))?;
            s.cmp(s.r32(s.c.eax.wrapping_add(0x18))?, s.c.ebx);
            if !s.zf() {
                return next_added(s);
            }
            s.c.eax = s.r32(s.c.eax.wrapping_add(0x20))?;
            push_true(s)?;
            s.c.edx = s.r32(s.c.eax)?;
            s.c.ecx = s.c.esi.wrapping_add(0x0c);
            s.set_arg(0x24, s.c.esp)?;
            s.push(s.c.ecx)?;
            s.c.ecx = s.c.eax;
            s.virtual_call(s.c.edx, 0x1c, 0x30_defd)
        }
        0x30_defd => next_added(s),
        0x30_df2e => free_added(s),
        0x30_df56 => query_end(s),
        0x30_df67 => {
            s.c.ecx = s.arg(0x74)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            leave_frame(s, 8)
        }
        _ => {
            frame(s, 0x37_53b8, 0x68)?;
            s.push_all(&[s.c.ebx, s.c.esi])?;
            s.c.ebx = s.c.ecx;
            s.c.eax = s.r32(s.c.ebx.wrapping_add(0x234))?;
            s.push_all(&[s.c.edi, s.c.eax])?;
            s.c.ecx = s.sp(0x40);
            s.call(STACK_ARRAY, 0x30_dd13)
        }
    }
}

// ---- 30df80: add an entity to the broadphase ----

fn add_broadphase(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_dfc4 => {
            s.c.edx = s.r32(s.c.esi.wrapping_add(0xcc))?;
            s.x87m(0x30_dfca, &[0xd9, 0x42, 0x08], s.c.edx.wrapping_add(8))?;
            s.c.ecx = s.r32(s.c.edi)?;
            s.x87m(0x30_dfcf, &[0xd8, 0x0d, 0xbc, 0xdb, 0x45, 0], HALF)?;
            s.c.eax = s.r32(s.c.ecx)?;
            s.c.edx = s.sp(0x20);
            s.push(s.c.edx)?;
            s.c.edx = s.r32(s.c.edi.wrapping_add(8))?;
            s.push(s.c.ecx)?;
            s.c.edx = s.add(s.c.edx, 0x20);
            s.x87m(0x30_dfe3, &[0xd9, 0x1c, 0x24], s.sp(0))?;
            s.push(s.c.edx)?;
            s.set_arg(0x88, 0)?;
            s.virtual_call(s.c.eax, 0x18, 0x30_dff5)
        }
        0x30_dff5 => {
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0xc4))?;
            s.c.eax = s.r32(s.c.ecx)?;
            s.c.edx = s.sp(0x0c);
            s.push(s.c.edx)?;
            s.c.edx = s.sp(0x24);
            s.push(s.c.edx)?;
            s.c.edx = s.c.edi.wrapping_add(0x10);
            s.push(s.c.edx)?;
            s.virtual_call(s.c.eax, 4, 0x30_e00e)
        }
        0x30_e00e => broadphase_pairs(s),
        0x30_e086 => {
            s.c.esi = s.r32(s.c.esi.wrapping_add(0x138))?;
            s.c.eax = s.c.esi.wrapping_add(0x100);
            s.w32(s.c.esi.wrapping_add(0x24), s.c.eax)?;
            s.c.eax = s.arg(0x58)?;
            s.c.ebx = s.zero();
            s.c.edi = s.zero();
            s.cmp(s.c.eax, s.c.ebx);
            if s.not_greater() {
                return collector_end(s);
            }
            island_pairs(s)
        }
        0x30_e0c3 => {
            s.c.eax = s.r32(s.c.esi.wrapping_add(8))?;
            // The capacity test cannot fail, so the grow never runs.
            s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
            s.w32(s.c.esi.wrapping_add(4), s.c.ebx)?;
            s.c.eax = s.arg(0x58)?;
            s.c.edi = s.inc(s.c.edi);
            s.cmp(s.c.edi, s.c.eax);
            if s.less() {
                return island_pairs(s);
            }
            collector_end(s)
        }
        0x30_e0ff | 0x30_e115 => broadphase_end(s),
        0x30_e126 => {
            s.c.ecx = s.arg(0x74)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            leave_frame(s, 4)
        }
        _ => {
            frame(s, 0x37_53e0, 0x68)?;
            s.push(s.c.ebx)?;
            s.c.ebx = s.r32(s.c.ebp.wrapping_add(8))?;
            s.c.eax = s.r32(s.c.ebx.wrapping_add(0x0c))?;
            s.logic(s.c.eax);
            s.push_all(&[s.c.esi, s.c.edi])?;
            s.c.edi = s.c.ebx.wrapping_add(0x0c);
            let shapeless = s.c.eax == 0;
            s.c.esi = s.c.ecx;
            if shapeless {
                return add_broadphase(s, 0x30_e126);
            }
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x234))?;
            s.push(s.c.eax)?;
            s.c.ecx = s.sp(0x10);
            s.call(STACK_ARRAY, 0x30_dfc4)
        }
    }
}

fn broadphase_pairs(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x10)?;
    s.logic(s.c.eax);
    if s.not_greater() {
        return broadphase_end(s);
    }
    let fixed = s.r8(s.c.ebx.wrapping_add(0x40))?;
    s.c.ecx = s.c.ecx & !0xff | fixed;
    s.logic8(fixed);
    if fixed == 0 {
        s.c.ebx = s.r32(s.c.ebx.wrapping_add(0x44))?;
        s.c.edx = s.arg(0x0c)?;
        s.push_all(&[0, 0, s.c.eax, s.c.edx])?;
        s.c.ecx = s.c.ebx;
        return s.call(PROCESS_PAIRS, 0x30_e115);
    }
    // A collector on the stack for the pairs of fixed entities.
    s.c.eax = s.sp(0x60);
    s.set_arg(0x4c, 0x41_38f0)?;
    s.set_arg(0x54, s.c.eax)?;
    s.set_arg(0x58, 0)?;
    s.set_arg(0x5c, 0x8000_0004)?;
    s.set_arg(0x50, s.c.edi)?;
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x138))?;
    s.c.ecx = s.sp(0x4c);
    s.w32(s.c.eax.wrapping_add(0x24), s.c.ecx)?;
    s.c.eax = s.r32(s.c.esi.wrapping_add(0xd0))?;
    s.logic(s.c.eax);
    s.w8(s.sp(0x7c), 1)?;
    s.c.eax = if s.c.eax == 0 {
        s.zero()
    } else {
        s.add(s.c.eax, 8)
    };
    s.c.edx = s.arg(0x10)?;
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x138))?;
    s.push(s.c.eax)?;
    s.c.eax = s.arg(0x10)?;
    s.push_all(&[0, 0, s.c.edx, s.c.eax])?;
    s.call(PAIRS_UPDATE, 0x30_e086)
}

fn island_pairs(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x54)?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.edi.wrapping_mul(4)))?;
    s.c.eax = s.r32(s.c.ecx.wrapping_add(0x84))?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x80))?;
    s.push_all(&[s.c.ebx, s.c.ebx])?;
    s.c.esi = s.c.ecx.wrapping_add(0x80);
    s.push_all(&[s.c.eax, s.c.edx])?;
    s.call(PROCESS_PAIRS, 0x30_e0c3)
}

fn collector_end(s: &mut Op) -> Step {
    s.c.ecx = s.sp(0x4c);
    s.w8(s.sp(0x7c), 0)?;
    s.call(COLLECTOR_END, 0x30_e0ff)
}

fn broadphase_end(s: &mut Op) -> Step {
    s.c.ecx = s.sp(0x0c);
    s.set_arg(0x7c, u32::MAX)?;
    s.call(STACK_ARRAY_END, 0x30_e126)
}

// ---- 30e3b0: add an action ----

fn add_action(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_e3fb => {
            s.c.ecx = s.arg(0x10)?;
            s.c.eax = s.zero();
            s.cmp(s.c.ecx, s.c.ebp);
            s.w32(s.c.edi.wrapping_add(0x0c), s.c.ebx)?;
            s.set_arg(0x38, s.c.eax)?;
            if s.not_greater() {
                return action_added(s);
            }
            s.push(s.c.esi)?;
            action_entity(s)
        }
        0x30_e433 => {
            let active = s.r8(s.c.esi.wrapping_add(0x29))?;
            s.c.eax = s.c.eax & !0xff | active;
            s.logic8(active);
            if active != 0 {
                return next_action_entity(s);
            }
            s.push(s.c.esi)?;
            s.c.ecx = s.c.ebx;
            s.call(REMOVE_CONSTRAINT_ISLANDS, 0x30_e442)
        }
        0x30_e442 | 0x30_e452 => next_action_entity(s),
        0x30_e46b => {
            s.c.eax = s.arg(0x1c)?;
            s.c.esp = s.add(s.c.esp, 8);
            s.logic(s.c.eax);
            s.set_arg(0x30, u32::MAX)?;
            if !s.sf() {
                return free_local(s, 0x14, 0x30_e499);
            }
            action_end(s)
        }
        0x30_e499 => action_end(s),
        _ => {
            s.link(0x37_5418)?;
            s.c.esp = s.sub(s.c.esp, 0x1c);
            s.push_all(&[s.c.ebx, s.c.ebp, s.c.edi])?;
            s.c.edi = s.arg(0x38)?;
            s.inc_half(s.c.edi.wrapping_add(6))?;
            s.c.eax = s.sp(0x18);
            s.c.ebp = s.zero();
            s.c.ebx = s.c.ecx;
            s.set_arg(0x0c, s.c.eax)?;
            s.set_arg(0x10, s.c.ebp)?;
            s.set_arg(0x14, 0x8000_0004)?;
            s.c.edx = s.r32(s.c.edi)?;
            s.c.eax = s.sp(0x0c);
            s.push(s.c.eax)?;
            s.c.ecx = s.c.edi;
            s.set_arg(0x34, s.c.ebp)?;
            s.virtual_call(s.c.edx, 0x18, 0x30_e3fb)
        }
    }
}

fn action_entity(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x10)?;
    s.c.eax = s.r32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)))?;
    s.c.esi = s.r32(s.c.eax.wrapping_add(0x44))?;
    s.cmp(s.r32(s.c.esi.wrapping_add(0x24))?, u32::MAX);
    let fixed = u32::from(s.zf());
    s.c.ecx = s.c.ecx & !0xff | fixed;
    s.logic8(fixed);
    if fixed != 0 {
        return next_action_entity(s);
    }
    s.logic(s.c.ebp);
    if s.c.ebp == 0 {
        s.push(s.c.edi)?;
        s.c.ecx = s.c.esi;
        s.c.ebp = s.c.eax;
        return s.call(ISLAND_ADD_ENTITY, 0x30_e433);
    }
    s.cmp(s.r32(s.c.ebp.wrapping_add(0x44))?, s.c.esi);
    if s.zf() {
        return next_action_entity(s);
    }
    s.push_all(&[s.c.eax, s.c.ebp])?;
    s.c.ecx = s.c.ebx;
    s.call(REQUEST_MERGE, 0x30_e452)
}

fn next_action_entity(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x3c)?;
    s.c.ecx = s.arg(0x14)?;
    s.c.eax = s.inc(s.c.eax);
    s.cmp(s.c.eax, s.c.ecx);
    s.set_arg(0x3c, s.c.eax)?;
    if s.less() {
        return action_entity(s);
    }
    s.c.esi = s.pop()?;
    action_added(s)
}

fn action_added(s: &mut Op) -> Step {
    s.push_all(&[s.c.edi, s.c.ebx])?;
    s.call(ENTITY_ADDED, 0x30_e46b)
}

fn action_end(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x28)?;
    s.c.eax = s.c.edi;
    s.c.edi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x28);
    s.ret(4)
}

// ---- 30e4b0 and 30e5e0: phantoms ----

/// The collision filter's `+8` interface in `eax`, or null.
fn filter_interface(s: &mut Op) {
    s.logic(s.c.eax);
    s.c.eax = if s.c.eax == 0 {
        s.zero()
    } else {
        s.add(s.c.eax, 8)
    };
}

/// `edi + 0xc`'s linked-pair pointer in `eax`.
fn phantom_handle(s: &mut Op) {
    s.c.eax = s.c.edi.wrapping_add(0x0c);
    s.logic(s.c.eax);
}

fn phantom_link(s: &mut Op) {
    s.c.eax = if s.c.eax == 0 {
        s.zero()
    } else {
        s.add(s.c.eax, 0x10)
    };
}

fn add_phantom(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_e4e9 => {
            s.c.edx = s.r32(s.c.edi)?;
            s.c.eax = s.sp(0x20);
            s.push(s.c.eax)?;
            s.c.ecx = s.c.edi;
            s.set_arg(0x50, 0)?;
            s.virtual_call(s.c.edx, 0x18, 0x30_e4fd)
        }
        0x30_e4fd => {
            phantom_handle(s);
            phantom_link(s);
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0xc4))?;
            s.c.edx = s.r32(s.c.ecx)?;
            s.c.ebx = s.sp(0x0c);
            s.push(s.c.ebx)?;
            s.c.ebx = s.sp(0x24);
            s.push_all(&[s.c.ebx, s.c.eax])?;
            s.virtual_call(s.c.edx, 4, 0x30_e521)
        }
        0x30_e521 => {
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x130))?;
            s.c.ecx = s.c.eax.wrapping_add(1);
            s.w32(s.c.esi.wrapping_add(0x130), s.c.ecx)?;
            s.w32(s.c.edi.wrapping_add(0x20), s.c.eax)?;
            s.c.eax = s.arg(0x10)?;
            s.logic(s.c.eax);
            if s.c.eax == 0 {
                return phantom_listed(s);
            }
            s.c.edx = s.arg(0x0c)?;
            s.push_all(&[s.c.eax, s.c.edx])?;
            s.call(PAIRS_SORT, 0x30_e546)
        }
        0x30_e546 => {
            s.c.eax = s.r32(s.c.esi.wrapping_add(0xd0))?;
            s.c.esp = s.add(s.c.esp, 8);
            filter_interface(s);
            s.c.ecx = s.arg(0x0c)?;
            s.push(s.c.eax)?;
            s.c.eax = s.arg(0x14)?;
            s.push_all(&[0, 0, s.c.eax, s.c.ecx])?;
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0x138))?;
            s.call(PAIRS_UPDATE, 0x30_e574)
        }
        0x30_e574 => phantom_listed(s),
        0x30_e59c => {
            s.c.esp = s.add(s.c.esp, 8);
            list_phantom(s)
        }
        0x30_e5b5 => {
            s.c.esp = s.add(s.c.esp, 8);
            s.c.ecx = s.sp(0x0c);
            s.set_arg(0x4c, u32::MAX)?;
            s.call(STACK_ARRAY_END, 0x30_e5c9)
        }
        0x30_e5c9 => {
            s.c.ecx = s.arg(0x44)?;
            s.c.eax = s.c.edi;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            leave_frame(s, 4)
        }
        _ => {
            frame(s, 0x37_5438, 0x38)?;
            s.push_all(&[s.c.ebx, s.c.esi, s.c.edi])?;
            s.c.edi = s.r32(s.c.ebp.wrapping_add(8))?;
            s.c.esi = s.c.ecx;
            s.w32(s.c.edi.wrapping_add(8), s.c.esi)?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x234))?;
            s.push(s.c.eax)?;
            s.c.ecx = s.sp(0x10);
            s.call(STACK_ARRAY, 0x30_e4e9)
        }
    }
}

/// `30e574`: reference the phantom and append it to the world's list.
fn phantom_listed(s: &mut Op) -> Step {
    s.inc_half(s.c.edi.wrapping_add(6))?;
    s.c.edx = s.r32(s.c.esi.wrapping_add(0x128))?;
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x124))?;
    s.c.ebx = s.c.esi.wrapping_add(0x120);
    s.c.edx = s.and(s.c.edx, 0x7fff_ffff);
    s.cmp(s.c.eax, s.c.edx);
    if s.zf() {
        return s.grow(s.c.ebx, 0x30_e59c);
    }
    list_phantom(s)
}

fn list_phantom(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebx.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.ebx)?;
    s.w32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.edi)?;
    s.c.eax = s.r32(s.c.ebx.wrapping_add(4))?;
    s.c.eax = s.inc(s.c.eax);
    s.push_all(&[s.c.edi, s.c.esi])?;
    s.w32(s.c.ebx.wrapping_add(4), s.c.eax)?;
    s.call(PHANTOM_ADDED, 0x30_e5b5)
}

fn remove_phantom(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_e60d => {
            s.c.edi = s.arg(0x30)?;
            phantom_handle(s);
            s.set_arg(0x28, 0)?;
            phantom_link(s);
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0xc4))?;
            s.c.edx = s.r32(s.c.ecx)?;
            s.c.ebp = s.sp(0x0c);
            s.push_all(&[s.c.ebp, s.c.eax])?;
            s.virtual_call(s.c.edx, 0x0c, 0x30_e638)
        }
        0x30_e638 => {
            s.c.eax = s.arg(0x10)?;
            s.logic(s.c.eax);
            if s.c.eax == 0 {
                return removed_listener(s);
            }
            s.push(s.c.eax)?;
            s.c.eax = s.arg(0x10)?;
            s.push(s.c.eax)?;
            s.call(PAIRS_SORT, 0x30_e64b)
        }
        0x30_e64b => {
            s.c.eax = s.r32(s.c.esi.wrapping_add(0xd0))?;
            s.c.esp = s.add(s.c.esp, 8);
            filter_interface(s);
            s.c.ecx = s.arg(0x10)?;
            s.c.edx = s.arg(0x0c)?;
            s.push_all(&[s.c.eax, s.c.ecx])?;
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0x138))?;
            s.push_all(&[s.c.edx, 0, 0])?;
            s.call(PAIRS_UPDATE, 0x30_e679)
        }
        0x30_e679 => removed_listener(s),
        0x30_e680 => {
            s.c.esp = s.add(s.c.esp, 8);
            let count = s.c.edi.wrapping_add(6);
            s.dec_half(count)?;
            let left = s.r16(count)?;
            s.cmp16(left, 0);
            let unreferenced = s.zf();
            s.w32(s.c.edi.wrapping_add(8), 0)?;
            if unreferenced {
                s.push(s.c.edi)?;
                return s.call(RELEASE_REFERENCE, 0x30_e69b);
            }
            unlist_phantom(s)
        }
        0x30_e69b => {
            let release = Release {
                object: s.c.edi,
                tested: 0x30_e69b,
                destroyed: 0x30_e6b2,
            };
            if release.kept(s) {
                s.w16(s.c.edi.wrapping_add(6), 1)?;
                return unlist_phantom(s);
            }
            let table = s.r32(s.c.edi)?;
            s.c.eax = table;
            release.destroy(s, table, 1)
        }
        0x30_e6b2 => unlist_phantom(s),
        0x30_e6fd => {
            s.c.ecx = s.arg(0x20)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.w32(s.head(), s.c.ecx)?;
            s.c.esp = s.add(s.c.esp, 0x20);
            s.ret(4)
        }
        _ => {
            s.link(0x37_5458)?;
            s.c.esp = s.sub(s.c.esp, 0x14);
            s.push_all(&[s.c.ebp, s.c.esi])?;
            s.c.esi = s.c.ecx;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x234))?;
            s.push_all(&[s.c.edi, s.c.eax])?;
            s.c.ecx = s.sp(0x10);
            s.call(STACK_ARRAY, 0x30_e60d)
        }
    }
}

fn removed_listener(s: &mut Op) -> Step {
    s.push_all(&[s.c.edi, s.c.esi])?;
    s.call(PHANTOM_REMOVED, 0x30_e680)
}

/// `30e6b2`: take the phantom out of the world's list by moving the last one.
fn unlist_phantom(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x124))?;
    s.c.eax = s.zero();
    s.logic(s.c.ecx);
    let mut found = false;
    if !s.not_greater() {
        s.c.edx = s.r32(s.c.esi.wrapping_add(0x120))?;
        loop {
            s.cmp(s.r32(s.c.edx)?, s.c.edi);
            if s.zf() {
                found = true;
                break;
            }
            s.c.eax = s.inc(s.c.eax);
            s.c.edx = s.add(s.c.edx, 4);
            s.cmp(s.c.eax, s.c.ecx);
            if !s.less() {
                break;
            }
        }
    }
    if !found {
        s.c.eax = s.or(s.c.eax, u32::MAX);
    }
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x124))?;
    s.c.ecx = s.dec(s.c.ecx);
    s.w32(s.c.esi.wrapping_add(0x124), s.c.ecx)?;
    s.c.esi = s.r32(s.c.esi.wrapping_add(0x120))?;
    s.c.ecx = s.r32(s.c.esi.wrapping_add(s.c.ecx.wrapping_mul(4)))?;
    s.w32(s.c.esi.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.ecx)?;
    s.c.ecx = s.sp(0x0c);
    s.set_arg(0x28, u32::MAX)?;
    s.call(STACK_ARRAY_END, 0x30_e6fd)
}

// ---- 30f2d0: add an entity ----

fn add_entity(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_f319 => {
            s.push(s.c.edi)?;
            s.c.ecx = s.c.esi;
            s.call(ADD_BROADPHASE, 0x30_f321)
        }
        0x30_f321 => {
            s.push(s.c.edi)?;
            s.w8(s.c.esi.wrapping_add(0x12c), s.c.ebx)?;
            s.inc_half(s.c.edi.wrapping_add(6))?;
            s.push(s.c.esi)?;
            s.call(ENTITY_LISTENERS, 0x30_f332)
        }
        0x30_f332 => {
            s.c.esp = s.add(s.c.esp, 8);
            s.c.eax = s.c.edi;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebx = s.pop()?;
            s.ret(4)
        }
        _ => {
            s.push_all(&[s.c.ebx, s.c.esi])?;
            s.c.esi = s.c.ecx;
            s.c.ebx = s.r8(s.c.esi.wrapping_add(0x12c))? as u8 as i8 as u32;
            s.push(s.c.edi)?;
            s.c.edi = s.arg(0x10)?;
            s.w8(s.c.esi.wrapping_add(0x12c), 1)?;
            let fixed = s.r8(s.c.edi.wrapping_add(0x40))?;
            s.c.eax = s.c.eax & !0xff | fixed;
            s.logic8(fixed);
            if fixed != 0 {
                s.c.eax = s.r32(s.c.esi.wrapping_add(0x134))?;
                s.c.ecx = s.c.eax.wrapping_sub(1);
                s.w32(s.c.esi.wrapping_add(0x134), s.c.ecx)?;
            } else {
                s.c.eax = s.r32(s.c.esi.wrapping_add(0x130))?;
                s.c.edx = s.c.eax.wrapping_add(1);
                s.w32(s.c.esi.wrapping_add(0x130), s.c.edx)?;
            }
            s.push(s.c.edi)?;
            s.c.ecx = s.c.esi;
            s.w32(s.c.edi.wrapping_add(0x20), s.c.eax)?;
            s.call(ADD_ISLAND, 0x30_f319)
        }
    }
}

// ---- 310a70: the world's destructor ----

/// The arrays freed at the end, as (capacity, data, frame state, element
/// shift, return address).
#[rustfmt::skip]
const ARRAYS: [(u32, u32, u32, u32, u32); 19] = [
    (0x128, 0x120, 0x12, 2, 0x31_0da5),
    (0x11c, 0x114, 0x11, 2, 0x31_0dd1),
    (0x110, 0x108, 0x10, 2, 0x31_0dfd),
    (0x104, 0x0fc, 0x0f, 2, 0x31_0e29),
    (0x0f8, 0x0f0, 0x0e, 2, 0x31_0e55),
    (0x0bc, 0x0b4, 0x0d, 2, 0x31_0e81),
    (0x0b0, 0x0a8, 0x0c, 2, 0x31_0ead),
    (0x0a4, 0x09c, 0x0b, 2, 0x31_0ed9),
    (0x098, 0x090, 0x0a, 2, 0x31_0f05),
    (0x08c, 0x084, 0x09, 2, 0x31_0f31),
    (0x080, 0x078, 0x08, 2, 0x31_0f5a),
    (0x074, 0x06c, 0x07, 2, 0x31_0f80),
    (0x068, 0x060, 0x06, 2, 0x31_0fa6),
    (0x05c, 0x054, 0x05, 2, 0x31_0fcc),
    (0x050, 0x048, 0x04, 2, 0x31_0ff2),
    (0x044, 0x03c, 0x03, 2, 0x31_1018),
    (0x028, 0x020, 0x02, 3, 0x31_103e),
    (0x01c, 0x014, 0x01, 2, 0x31_1064),
    (0x010, 0x008, 0x00, 2, 0x31_1089),
];

/// Free array `index` of [`ARRAYS`] and those after it.
fn free_arrays(s: &mut Op, index: usize) -> Step {
    for &(capacity, data, state, shift, resume) in &ARRAYS[index..] {
        s.c.eax = s.r32(s.c.esi.wrapping_add(capacity))?;
        s.logic(s.c.eax);
        let state = if state == 0 { s.c.ebx } else { state };
        s.w8(s.sp(0x20), state)?;
        if s.sf() {
            continue;
        }
        s.c.edx = s.r32(s.c.esi.wrapping_add(data))?;
        s.c.ecx = s.r32(MEMORY)?;
        s.c.edi = s.r32(s.c.ecx)?;
        s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
        s.push(0x12)?;
        s.c.eax = s.shl(s.c.eax, shift);
        s.push_all(&[s.c.eax, s.c.edx])?;
        return s.virtual_call(s.c.edi, 0x14, resume);
    }
    destructed(s)
}

/// `311089`.
fn destructed(s: &mut Op) -> Step {
    s.w32(s.c.esi, 0x45_2c1c)?;
    s.c.eax = s.zero();
    let flags = s.r16(s.c.esi.wrapping_add(4))?;
    s.c.eax = s.c.eax & !0xffff | flags;
    s.logic8(flags >> 8);
    let sized = s.sf();
    s.c.edi = s.pop()?;
    s.set_arg(0x1c, 0x14)?;
    s.c.ebp = s.pop()?;
    if sized {
        s.c.eax = s.and(s.c.eax, 0x7fff);
        s.push(s.c.ebx)?;
        s.c.ecx = s.c.esi;
        s.w16(s.c.esi.wrapping_add(4), s.c.eax)?;
        return s.call(FREE_SIZED, 0x31_10b4);
    }
    destructor_end(s)
}

fn destructor_end(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x10)?;
    s.w32(s.c.esi, 0x45_2c30)?;
    s.c.esi = s.pop()?;
    s.c.ebx = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x14);
    s.ret(0)
}

/// Call the entity removal on the world, its arguments pushed.
fn remove_entity(s: &mut Op, resume: u32) -> Step {
    s.c.ecx = s.c.esi;
    s.call(REMOVE_ENTITY, resume)
}

fn pending(s: &mut Op) -> Step {
    s.cmp(s.r32(s.c.esi.wrapping_add(0x124))?, s.c.ebx);
    s.w8(s.c.esi.wrapping_add(0x12c), s.c.ebx)?;
    if s.not_greater() {
        return active_entities(s);
    }
    phantom(s)
}

fn phantom(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x120))?;
    s.c.ecx = s.r32(s.c.eax)?;
    s.push(s.c.ecx)?;
    s.c.ecx = s.c.esi;
    s.call(REMOVE_PHANTOM, 0x31_0ad0)
}

fn active_entities(s: &mut Op) -> Step {
    s.cmp(s.r32(s.c.esi.wrapping_add(0x0c))?, s.c.ebx);
    if s.not_greater() {
        return inactive_entities(s);
    }
    active_entity(s)
}

fn active_entity(s: &mut Op) -> Step {
    s.c.edx = s.r32(s.c.esi.wrapping_add(8))?;
    s.c.eax = s.r32(s.c.edx)?;
    s.c.ecx = s.r32(s.c.eax.wrapping_add(0x3c))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.push(s.c.edx)?;
    s.c.eax = s.sp(0x0f);
    s.push(s.c.eax)?;
    remove_entity(s, 0x31_0af7)
}

fn inactive_entities(s: &mut Op) -> Step {
    s.cmp(s.r32(s.c.esi.wrapping_add(0x18))?, s.c.ebx);
    if s.not_greater() {
        return listeners(s);
    }
    inactive_entity(s)
}

fn inactive_entity(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x14))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.eax = s.r32(s.c.edx.wrapping_add(0x3c))?;
    s.c.ecx = s.r32(s.c.eax)?;
    s.push(s.c.ecx)?;
    s.c.edx = s.sp(0x0f);
    s.push(s.c.edx)?;
    remove_entity(s, 0x31_0b18)
}

/// `310b1d`: release the world's referenced listeners.
fn listeners(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0xf4))?;
    s.cmp(s.c.eax, s.c.ebx);
    let none = s.zf();
    s.push_all(&[s.c.ebp, s.c.edi])?;
    if none {
        return fixed_body(s);
    }
    s.c.ebp = s.zero();
    s.cmp(s.c.eax, s.c.ebx);
    if s.not_greater() {
        return listeners_dropped(s);
    }
    listener(s)
}

fn listener(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0xf0))?;
    s.c.edi = s.r32(s.c.eax.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
    let release = Release {
        object: s.c.edi,
        tested: 0x31_0b49,
        destroyed: 0x31_0b60,
    };
    let zero = s.c.ebx;
    match release.start(s, zero)? {
        Some(call) => Ok(call),
        None => next_listener(s),
    }
}

fn next_listener(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0xf4))?;
    s.c.ebp = s.inc(s.c.ebp);
    s.cmp(s.c.ebp, s.c.eax);
    if s.less() {
        return listener(s);
    }
    listeners_dropped(s)
}

fn listeners_dropped(s: &mut Op) -> Step {
    s.w32(s.c.esi.wrapping_add(0xf4), s.c.ebx)?;
    fixed_body(s)
}

fn fixed_body(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x38))?;
    s.push(s.c.eax)?;
    s.c.ecx = s.sp(0x17);
    s.push(s.c.ecx)?;
    remove_entity(s, 0x31_0b81)
}

fn fixed_island(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x2c))?;
    s.w32(s.c.esi.wrapping_add(0x38), s.c.ebx)?;
    s.cmp(s.r32(s.c.eax.wrapping_add(0x40))?, s.c.ebx);
    if s.not_greater() {
        return fixed_island_gone(s);
    }
    fixed_entity(s)
}

fn fixed_entity(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x2c))?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x3c))?;
    s.c.eax = s.r32(s.c.edx)?;
    s.push(s.c.eax)?;
    s.c.ecx = s.sp(0x17);
    s.push(s.c.ecx)?;
    remove_entity(s, 0x31_0bcb)
}

fn fixed_island_gone(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x2c))?;
    s.cmp(s.c.ecx, s.c.ebx);
    if !s.zf() {
        s.c.eax = s.r32(s.c.ecx)?;
        s.push(1)?;
        return s.virtual_call(s.c.eax, 0, 0x31_0be0);
    }
    islands(s)
}

fn islands(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x118))?;
    s.c.ebp = s.zero();
    s.cmp(s.c.eax, s.c.ebx);
    s.w32(s.c.esi.wrapping_add(0x2c), s.c.ebx)?;
    if s.not_greater() {
        return islands_gone(s);
    }
    island(s)
}

fn island(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x114))?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
    s.call(RELEASE_ENTITY, 0x31_0bfe)
}

fn next_island_release(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x118))?;
    s.c.ebp = s.inc(s.c.ebp);
    s.cmp(s.c.ebp, s.c.eax);
    if s.less() {
        return island(s);
    }
    islands_gone(s)
}

fn islands_gone(s: &mut Op) -> Step {
    s.push(s.c.esi)?;
    s.w32(s.c.esi.wrapping_add(0x118), s.c.ebx)?;
    s.call(WORLD_DELETED, 0x31_0c45)
}

/// The dispatcher, broadphase and filter, each released in turn. `ebp` is 1
/// from the first of these on.
fn dispatcher(s: &mut Op) -> Step {
    s.c.edi = s.r32(s.c.esi.wrapping_add(0xc4))?;
    s.c.esp = s.add(s.c.esp, 4);
    let release = Release {
        object: s.c.edi,
        tested: 0x31_0c5e,
        destroyed: 0x31_0c77,
    };
    let zero = s.c.ebx;
    match release.start(s, zero)? {
        Some(call) => Ok(call),
        None => {
            s.c.ebp = 1;
            broadphase(s)
        }
    }
}

/// Release the object at `[esi+slot]`, clearing the previous slot first.
fn release_slot(
    s: &mut Op,
    cleared: u32,
    slot: u32,
    tested: u32,
    destroyed: u32,
    next: fn(&mut Op) -> Step,
) -> Step {
    s.c.edi = s.r32(s.c.esi.wrapping_add(slot))?;
    if cleared != 0 {
        s.w32(s.c.esi.wrapping_add(cleared), s.c.ebx)?;
    }
    let release = Release {
        object: s.c.edi,
        tested,
        destroyed,
    };
    let zero = s.c.ebx;
    match release.start(s, zero)? {
        Some(call) => Ok(call),
        None => next(s),
    }
}

/// After the reference test of a world slot: keep it with `ebp`, or destroy
/// it through the table retail loads into `edx` or `eax`.
fn slot_tested(s: &mut Op, destroyed: u32, edx: bool, next: fn(&mut Op) -> Step) -> Step {
    let release = Release {
        object: s.c.edi,
        tested: 0,
        destroyed,
    };
    if release.kept(s) {
        s.w16(s.c.edi.wrapping_add(6), s.c.ebp)?;
        return next(s);
    }
    let table = s.r32(s.c.edi)?;
    if edx {
        s.c.edx = table;
    } else {
        s.c.eax = table;
    }
    let flag = s.c.ebp;
    release.destroy(s, table, flag)
}

fn broadphase(s: &mut Op) -> Step {
    release_slot(s, 0xc4, 0xc8, 0x31_0c9a, 0x31_0cae, filter)
}

fn filter(s: &mut Op) -> Step {
    release_slot(s, 0xc8, 0x250, 0x31_0cca, 0x31_0cde, pairs)
}

fn pairs(s: &mut Op) -> Step {
    s.c.edi = s.r32(s.c.esi.wrapping_add(0x138))?;
    s.cmp(s.c.edi, s.c.ebx);
    if !s.zf() {
        s.c.ecx = s.c.edi;
        return s.call(PAIRS_END, 0x31_0cef);
    }
    listener_object(s)
}

fn listener_object(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x13c))?;
    s.cmp(s.c.ecx, s.c.ebx);
    if !s.zf() {
        s.c.edx = s.r32(s.c.ecx)?;
        s.push(s.c.ebp)?;
        return s.virtual_call(s.c.edx, 0, 0x31_0d11);
    }
    world_filter(s)
}

fn world_filter(s: &mut Op) -> Step {
    release_slot(s, 0, 0xd0, 0x31_0d27, 0x31_0d3b, solver)
}

fn solver(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0xcc))?;
    s.c.eax = s.r32(s.c.ecx.wrapping_add(0x0c))?;
    solver_free(s, 0x20, 0x31_0d54)
}

fn solver_free(s: &mut Op, bytes: u32, resume: u32) -> Step {
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.push_all(&[0x1a, bytes, s.c.eax])?;
    s.virtual_call(s.c.edx, 0x14, resume)
}

fn deactivator(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x254))?;
    s.cmp(s.c.ecx, s.c.ebx);
    if !s.zf() {
        s.c.eax = s.r32(s.c.ecx)?;
        s.push(s.c.ebp)?;
        return s.virtual_call(s.c.eax, 0, 0x31_0d79);
    }
    free_arrays(s, 0)
}

fn world_destructor(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x31_0aac => pending(s),
        0x31_0ad0 => {
            s.cmp(s.r32(s.c.esi.wrapping_add(0x124))?, s.c.ebx);
            if !s.not_greater() {
                return phantom(s);
            }
            active_entities(s)
        }
        0x31_0af7 => {
            s.cmp(s.r32(s.c.esi.wrapping_add(0x0c))?, s.c.ebx);
            if !s.not_greater() {
                return active_entity(s);
            }
            inactive_entities(s)
        }
        0x31_0b18 => {
            s.cmp(s.r32(s.c.esi.wrapping_add(0x18))?, s.c.ebx);
            if !s.not_greater() {
                return inactive_entity(s);
            }
            listeners(s)
        }
        0x31_0b49 => {
            let release = Release {
                object: s.c.edi,
                tested: 0x31_0b49,
                destroyed: 0x31_0b60,
            };
            if release.kept(s) {
                s.w16(s.c.edi.wrapping_add(6), 1)?;
                return next_listener(s);
            }
            let table = s.r32(s.c.edi)?;
            s.c.edx = table;
            release.destroy(s, table, 1)
        }
        0x31_0b60 => next_listener(s),
        0x31_0b81 => {
            s.c.edi = s.r32(s.c.esi.wrapping_add(0x38))?;
            let release = Release {
                object: s.c.edi,
                tested: 0x31_0b94,
                destroyed: 0x31_0bab,
            };
            let zero = s.c.ebx;
            match release.start(s, zero)? {
                Some(call) => Ok(call),
                None => fixed_island(s),
            }
        }
        0x31_0b94 => {
            let release = Release {
                object: s.c.edi,
                tested: 0x31_0b94,
                destroyed: 0x31_0bab,
            };
            if release.kept(s) {
                s.w16(s.c.edi.wrapping_add(6), 1)?;
                return fixed_island(s);
            }
            let table = s.r32(s.c.edi)?;
            s.c.edx = table;
            release.destroy(s, table, 1)
        }
        0x31_0bab => fixed_island(s),
        0x31_0bcb => {
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x2c))?;
            s.cmp(s.r32(s.c.edx.wrapping_add(0x40))?, s.c.ebx);
            if !s.not_greater() {
                return fixed_entity(s);
            }
            fixed_island_gone(s)
        }
        0x31_0be0 => islands(s),
        0x31_0bfe => {
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x114))?;
            s.c.edi = s.r32(s.c.edx.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
            let release = Release {
                object: s.c.edi,
                tested: 0x31_0c17,
                destroyed: 0x31_0c2e,
            };
            let zero = s.c.ebx;
            match release.start(s, zero)? {
                Some(call) => Ok(call),
                None => next_island_release(s),
            }
        }
        0x31_0c17 => {
            let release = Release {
                object: s.c.edi,
                tested: 0x31_0c17,
                destroyed: 0x31_0c2e,
            };
            if release.kept(s) {
                s.w16(s.c.edi.wrapping_add(6), 1)?;
                return next_island_release(s);
            }
            let table = s.r32(s.c.edi)?;
            s.c.eax = table;
            release.destroy(s, table, 1)
        }
        0x31_0c2e => next_island_release(s),
        0x31_0c45 => dispatcher(s),
        0x31_0c5e => {
            let release = Release {
                object: s.c.edi,
                tested: 0x31_0c5e,
                destroyed: 0x31_0c77,
            };
            let kept = release.kept(s);
            s.c.ebp = 1;
            if kept {
                s.w16(s.c.edi.wrapping_add(6), s.c.ebp)?;
                return broadphase(s);
            }
            let (table, flag) = (s.r32(s.c.edi)?, s.c.ebp);
            s.c.edx = table;
            release.destroy(s, table, flag)
        }
        0x31_0c77 => broadphase(s),
        0x31_0c9a => slot_tested(s, 0x31_0cae, false, filter),
        0x31_0cae => filter(s),
        0x31_0cca => slot_tested(s, 0x31_0cde, true, pairs),
        0x31_0cde => pairs(s),
        0x31_0cef => {
            s.c.ecx = s.r32(MEMORY)?;
            s.c.eax = s.r32(s.c.ecx)?;
            s.push_all(&[0x22, 0x104, s.c.edi])?;
            s.virtual_call(s.c.eax, 0x14, 0x31_0d02)
        }
        0x31_0d02 => listener_object(s),
        0x31_0d11 => world_filter(s),
        0x31_0d27 => slot_tested(s, 0x31_0d3b, false, solver),
        0x31_0d3b => solver(s),
        0x31_0d54 => {
            s.c.eax = s.r32(s.c.esi.wrapping_add(0xcc))?;
            solver_free(s, 0x10, 0x31_0d6a)
        }
        0x31_0d6a => deactivator(s),
        0x31_0d79 => free_arrays(s, 0),
        0x31_10b4 => destructor_end(s),
        _ => {
            if let Some(index) = ARRAYS.iter().position(|a| a.4 == pc) {
                return free_arrays(s, index + 1);
            }
            s.link(0x37_57af)?;
            s.c.esp = s.sub(s.c.esp, 8);
            s.push_all(&[s.c.ebx, s.c.esi])?;
            s.c.esi = s.c.ecx;
            s.set_arg(0x0c, s.c.esi)?;
            s.w32(s.c.esi, 0x41_39d8)?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x24))?;
            s.c.ebx = s.zero();
            s.cmp(s.c.eax, s.c.ebx);
            let pending_removes = !s.not_greater();
            s.set_arg(0x18, 0x13)?;
            if pending_removes {
                return s.call(PENDING_REMOVES, 0x31_0aac);
            }
            pending(s)
        }
    }
}
