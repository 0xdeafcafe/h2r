//! `c_list_item_widget` and `c_text_widget`: construction, focus and event
//! methods of a list row, and the setup, drawing, measuring and string
//! methods of a text block. Memory is read and written in the retail order,
//! registers and flags are left as the original leaves them, and every guest
//! callee and virtual method is still called.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:list_display_methods";
pub(crate) const NAME: &str = "UI list row and text block method";

enum Trap {
    Memory(GuestFault),
    /// The exception the instruction at this address raises.
    Raise(u32, GuestException),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Outcome = Result<TransferAbi, Trap>;
/// One method: `pc` is its entry, or the call of its own it resumes after.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and FNV-1a.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

// In address order.
static SITES: &[Site] = &[
    site(
        0x24_abae,
        50,
        0x36b7_f2a0_0cf5_81ec,
        construct_row,
        &[0x24_abbb],
    ),
    site(
        0x24_abe0,
        37,
        0xc94d_ea17_fcc8_6b93,
        update_row,
        &[0x24_abee, 0x24_abf7, 0x24_abfc],
    ),
    site(
        0x24_ac05,
        82,
        0x2000_115f_505c_3530,
        handle_event,
        &[0x24_ac33, 0x24_ac3b, 0x24_ac47, 0x24_ac53],
    ),
    site(
        0x24_ac57,
        31,
        0x8dec_ee71_6bb1_99c2,
        should_render,
        &[0x24_ac5f, 0x24_ac6a],
    ),
    site(0x24_ac76, 10, 0x431e_e532_f099_2336, contains_data, &[]),
    site(
        0x24_ac80,
        139,
        0x10cc_24c1_2429_f54e,
        received_focus,
        &[0x24_ac90, 0x24_aca0, 0x24_acff, 0x24_ad08],
    ),
    site(
        0x24_ad0b,
        205,
        0x4d3c_2733_66f4_41f0,
        lost_focus,
        &[0x24_ad1b, 0x24_ad68, 0x24_add3],
    ),
    site(
        0x24_add8,
        80,
        0x4449_5692_f85d_7f61,
        update_child_bitmaps,
        &[0x24_adee, 0x24_adfc, 0x24_ae16, 0x24_ae1f, 0x24_ae22],
    ),
    site(
        0x24_ae28,
        29,
        0x5022_359e_6aa5_38c5,
        send_signal,
        &[0x24_ae3c],
    ),
    site(
        0x25_371e,
        40,
        0x74bb_c36f_c090_9c4d,
        construct_for_controller,
        &[0x25_3738],
    ),
    site(
        0x25_3746,
        31,
        0x3d6e_5ab2_cfcc_5345,
        construct_text,
        &[0x25_3755],
    ),
    site(
        0x25_3765,
        321,
        0xcd4e_7525_4aee_7f20,
        setup_from_block,
        &[
            0x25_3779, 0x25_37f8, 0x25_3824, 0x25_382b, 0x25_3838, 0x25_3844, 0x25_3853, 0x25_386c,
            0x25_387d, 0x25_388e, 0x25_3898, 0x25_389f,
        ],
    ),
    site(
        0x25_38a6,
        79,
        0x05cb_214e_9808_2b57,
        setup_without_block,
        &[0x25_38ef],
    ),
    site(
        0x25_38f5,
        382,
        0xc8a7_4bf6_6035_913d,
        render,
        &[
            0x25_3919, 0x25_3934, 0x25_393e, 0x25_3945, 0x25_398b, 0x25_39d2, 0x25_39d9, 0x25_39e3,
            0x25_39fc, 0x25_3a1d, 0x25_3a39, 0x25_3a56, 0x25_3a69,
        ],
    ),
    site(
        0x25_3a73,
        65,
        0xfa51_18d4_b9ab_1c0e,
        caret_bounds,
        &[0x25_3a81, 0x25_3a90, 0x25_3aa8, 0x25_3aaf],
    ),
    site(
        0x25_3ab4,
        58,
        0xf622_faca_b852_b7c3,
        text_bounds,
        &[0x25_3ac1, 0x25_3ad0, 0x25_3ae5, 0x25_3aea],
    ),
    site(
        0x25_3af2,
        40,
        0xe8e2_b9ef_159b_7f6f,
        set_if_precached,
        &[0x25_3af9, 0x25_3b05, 0x25_3b10],
    ),
    site(
        0x25_3b65,
        100,
        0x6209_6687_07cc_e1d3,
        set_id_if_precached,
        &[
            0x25_3b7b, 0x25_3b96, 0x25_3b9d, 0x25_3bab, 0x25_3bb7, 0x25_3bc5,
        ],
    ),
    site(
        0x25_3bc9,
        61,
        0x2be3_0fd3_9b4d_490f,
        set_button_key,
        &[0x25_3bd7, 0x25_3bef, 0x25_3bf6, 0x25_3c04],
    ),
    site(
        0x25_3c06,
        52,
        0x5cf6_8e37_9f81_b66f,
        block_reference,
        &[0x25_3c0e, 0x25_3c19],
    ),
    site(
        0x25_3c3a,
        81,
        0x03a1_768e_1f21_a1f4,
        set_from_list,
        &[0x25_3c46, 0x25_3c4f, 0x25_3c87],
    ),
];

/// The direct callees this module does not itself replace.
const CALLEES: [u32; 31] = [
    0x13_ee20, 0x13_fb70, 0x14_8350, 0x14_96f6, 0x22_cc8e, 0x22_cd0a, 0x22_cd48, 0x22_d0e3,
    0x22_d108, 0x22_e27b, 0x22_e391, 0x22_e3b4, 0x22_e9aa, 0x22_e9c6, 0x22_ec73, 0x22_eeee,
    0x22_f0ff, 0x22_f871, 0x22_f899, 0x23_0134, 0x23_5d69, 0x23_6299, 0x23_63d4, 0x24_bd3b,
    0x24_c0b3, 0x24_c40b, 0x24_c7c1, 0x25_3b1a, 0x2b_0a14, 0x2b_0a57, 0x2b_ac82,
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.into_iter()
}

fn site_matches(x: &Xbe<'_>, s: &Site) -> bool {
    x.bytes_at(s.entry, s.len)
        .is_ok_and(|body| fnv64(body) == s.hash)
}

fn execute(
    run: Run,
    pc: u32,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
) -> Result<TransferAbi, GuestFault> {
    let result = run(pc, cpu, &mut ctx.memory());
    match result {
        Ok(transfer) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
        Err(Trap::Raise(pc, exception)) => {
            cpu.eip = pc;
            Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            })))
        }
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown {NAME} at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate {NAME} or resume at {entry:#x}"
        );
        ensure!(site_matches(x, site), "unexpected {NAME} at {entry:#x}");
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            execute(run, entry, cpu, ctx)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                execute(run, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Instructions.

const STATUS: u32 = 0x8d5;
const DF: u32 = 1 << 10;

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// `test r8, r8` of the low byte: whether it is zero.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value as u8 as i8 as u32);
    value as u8 == 0
}

fn set_low(value: u32, byte: u8) -> u32 {
    value & !0xff | u32::from(byte)
}

fn set_word(value: u32, word: u16) -> u32 {
    value & !0xffff | u32::from(word)
}

fn pushes(cpu: &mut CpuAbi, mem: &mut Guest, values: &[u32]) -> Result<(), GuestFault> {
    values.iter().try_for_each(|&v| push(cpu, mem, v))
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, size: u32) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    if size != 0 {
        sub_flags(cpu, cpu.esp, size, 32);
        cpu.esp = cpu.esp.wrapping_sub(size);
    }
    Ok(())
}

fn leave(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

fn half(mem: &Guest, address: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(address)?))
}

fn set_half(mem: &mut Guest, address: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(address, (value as u16).to_le_bytes())
}

fn signed_half(mem: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(half(mem, address)? as i16 as u32)
}

/// `call [[object] + slot]`, the table already in a register.
fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Outcome {
    let target = mem.u32(table.wrapping_add(slot))?;
    Ok(mem.call(cpu, target, resume)?)
}

fn call(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Outcome {
    Ok(mem.call(cpu, target, resume)?)
}

fn ret(cpu: &mut CpuAbi, mem: &mut Guest, bytes: u32) -> Outcome {
    Ok(mem.ret(cpu, bytes)?)
}

/// `count` dwords of `movsd`.
fn movsd(cpu: &mut CpuAbi, mem: &mut Guest, count: u32) -> Result<(), GuestFault> {
    let stride = if cpu.eflags & DF != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    for _ in 0..count {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(stride);
        cpu.edi = cpu.edi.wrapping_add(stride);
    }
    Ok(())
}

/// `rep stosd`, element-wise so a fault leaves the same progress.
fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let stride = if cpu.eflags & DF != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(stride);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `movss xmm, [address]`.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, register: usize, address: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(address)?).to_le_bytes();
    Ok(())
}

/// `movss [address], xmm`.
fn store_ss(
    cpu: &CpuAbi,
    mem: &mut Guest,
    address: u32,
    register: usize,
) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[register];
    mem.write(address, [a, b, c, d])
}

/// `mulss xmm0, [address]` at `pc`.
fn multiply_ss(cpu: &mut CpuAbi, mem: &Guest, pc: u32, address: u32) -> Result<(), Trap> {
    let value = mem.u32(address)?;
    let a = u128::from_le_bytes(cpu.xmm[0]);
    let product = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::MulSs, &[a, value.into()])
        .map_err(|_| Trap::Raise(pc, GuestException::SimdException))?;
    cpu.xmm[0] = product.to_le_bytes();
    Ok(())
}

struct Operands<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, address: u32, buffer: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(address, buffer, 1).map_err(|fault| {
            self.fault = Some(fault);
            address
        })
    }

    // The only stores here are `fstp`'s dwords.
    fn write(&mut self, address: u32, buffer: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buffer.try_into().map_err(|_| address)?;
        self.mem.write(address, bytes).map_err(|fault| {
            self.fault = Some(fault);
            address
        })
    }
}

/// The `fld` or `fstp` dword at `pc`, on its memory operand at `address`.
fn x87(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, bytes: &[u8], address: u32) -> Result<(), Trap> {
    let status = cpu.x87.status;
    if status & 0x80 != 0 {
        return Err(Trap::Raise(pc, GuestException::FpError { status }));
    }
    let instruction = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut operands = Operands { mem, fault: None };
    if recomp::x87::exec(&mut interp, &mut operands, &instruction).is_err() {
        return Err(match operands.fault {
            Some(fault) => Trap::Memory(fault),
            None => Trap::Raise(pc, GuestException::FpError { status }),
        });
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    interp.x87.data_pointer = address;
    interp.x87.data_selector = GUEST_DS;
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eflags = after.eflags;
    cpu.eflags_defined = after.eflags_defined;
    Ok(())
}

// List rows.

fn construct_row(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x24_abae {
        pushes(cpu, mem, &[cpu.esi, 0, 2])?;
        cpu.eax = pop(cpu, mem)?;
        cpu.esi = cpu.ecx;
        return call(cpu, mem, 0x2b_ac82, 0x24_abbb);
    }
    let this = cpu.esi;
    let at = |offset| this.wrapping_add(offset);
    let clear = |mem: &mut Guest, address| -> Result<(), GuestFault> {
        mem.u32(address)?;
        mem.set_u32(address, 0)
    };
    mem.u32(at(0x70))?;
    mem.set_u32(at(0x70), u32::MAX)?;
    logic(cpu, u32::MAX);
    clear(mem, at(0x74))?;
    logic(cpu, 0);
    mem.set_u32(at(0), 0x45_9f10)?;
    clear(mem, at(0x78))?;
    clear(mem, at(0x7c))?;
    mem.set_u32(at(4), 2)?;
    mem.set_u8(at(0x6d), 1)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

fn update_row(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_abe0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0x10))?;
            cpu.eax = cpu.edi;
            call(cpu, mem, 0x24_c0b3, 0x24_abee)
        }
        0x24_abee => {
            cpu.edx = mem.u32(cpu.edi)?;
            pushes(cpu, mem, &[cpu.eax, cpu.esi])?;
            cpu.ecx = cpu.edi;
            virtual_call(cpu, mem, cpu.edx, 0x50, 0x24_abf7)
        }
        0x24_abf7 => call(cpu, mem, 0x24_add8, 0x24_abfc),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.ecx = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x22_e391))
        }
    }
}

fn handle_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_ac05 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x10))?;
            let kind = mem.u32(cpu.eax.wrapping_add(4))?;
            sub_flags(cpu, kind, 1, 32);
            let slot = cpu.esp.wrapping_add(8);
            cpu.eax = mem.u32(slot)?;
            if kind == 1 && pressed(cpu, mem)? {
                cpu.eax = slot;
                push(cpu, mem, cpu.eax)?;
                cpu.eax = cpu.esi.wrapping_add(0x7c);
                return call(cpu, mem, 0x24_c7c1, 0x24_ac33);
            }
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x22_ec73, 0x24_ac53)
        }
        0x24_ac33 => {
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            call(cpu, mem, 0x23_6299, 0x24_ac3b)
        }
        0x24_ac3b => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x10))?;
            let event = mem.u32(cpu.esp.wrapping_add(8))?;
            push(cpu, mem, event)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            virtual_call(cpu, mem, cpu.eax, 0x28, 0x24_ac47)
        }
        _ => {
            if pc == 0x24_ac47 {
                cpu.eax = set_low(cpu.eax, 1);
            }
            cpu.esi = pop(cpu, mem)?;
            ret(cpu, mem, 4)
        }
    }
}

/// An event of type 5 with component 0 or 12.
fn pressed(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let kind = mem.u32(cpu.eax)?;
    sub_flags(cpu, kind, 5, 32);
    if kind != 5 {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
    logic(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        return Ok(true);
    }
    sub_flags(cpu, cpu.ecx, 0xc, 32);
    Ok(cpu.ecx == 0xc)
}

fn should_render(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_ac57 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = mem.u32(cpu.esi)?;
            virtual_call(cpu, mem, cpu.eax, 0x44, 0x24_ac5f)
        }
        0x24_ac5f if !zero8(cpu, cpu.eax) => {
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x22_e3b4, 0x24_ac6a)
        }
        _ => {
            if pc == 0x24_ac6a && !zero8(cpu, cpu.eax) {
                cpu.eax = set_low(cpu.eax, 1);
            } else {
                cpu.eax = set_low(cpu.eax, 0);
                zero8(cpu, 0);
            }
            cpu.esi = pop(cpu, mem)?;
            ret(cpu, mem, 0)
        }
    }
}

fn contains_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    let item = mem.u32(cpu.ecx.wrapping_add(0x70))?;
    sub_flags(cpu, item, u32::MAX, 32);
    cpu.eax = u32::from(item != u32::MAX);
    ret(cpu, mem, 0)
}

/// The words of the focus event both focus methods build at `ebp-0x34`,
/// around the animation record at `record`, from `ebp-0x28` to `ebp-0x18`.
fn event_words(cpu: &mut CpuAbi, mem: &mut Guest, zero: u32) -> Result<(), GuestFault> {
    set_half(mem, local(cpu, -0x2a), zero)?;
    set_half(mem, local(cpu, -0x28), 1)?;
    set_half(mem, local(cpu, -0x26), zero)?;
    for offset in [-0x24, -0x20, -0x1c, -0x18] {
        mem.set_u32(local(cpu, offset), zero)?;
    }
    Ok(())
}

fn received_focus(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_ac80 => {
            frame(cpu, mem, 0x34)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x22_f0ff, 0x24_ac90)
        }
        0x24_ac90 if zero8(cpu, cpu.eax) => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x10))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            push(cpu, mem, cpu.edi)?;
            call(cpu, mem, 0x24_bd3b, 0x24_aca0)
        }
        0x24_aca0 => {
            cpu.xmm[0] = [0; 16];
            mem.set_u32(local(cpu, -0x34), 4)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc))?;
            mem.set_u32(local(cpu, -0x30), cpu.ecx)?;
            cpu.ecx = set_word(cpu.ecx, half(mem, cpu.eax.wrapping_add(8))?);
            set_half(mem, local(cpu, -0x2c), cpu.ecx)?;
            event_words(cpu, mem, cpu.edi)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.ecx = local(cpu, -0x34);
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            cpu.eax = mem.u32(cpu.esi)?;
            for offset in [-8, -0xc, -0x10] {
                store_ss(cpu, mem, local(cpu, offset), 0)?;
            }
            load_ss(cpu, mem, 0, 0x45_dbc0)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            store_ss(cpu, mem, local(cpu, -4), 0)?;
            virtual_call(cpu, mem, cpu.eax, 0x14, 0x24_acff)
        }
        0x24_ac90 | 0x24_acff => {
            if pc == 0x24_acff {
                cpu.edi = pop(cpu, mem)?;
            }
            cpu.eax = cpu.esi.wrapping_add(0x78);
            call(cpu, mem, 0x24_ae28, 0x24_ad08)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 0)
        }
    }
}

fn lost_focus(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_ad0b => {
            frame(cpu, mem, 0x34)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x22_f0ff, 0x24_ad1b)
        }
        0x24_ad1b => {
            if !zero8(cpu, cpu.eax) {
                return leave_focus(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x10))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = logic(cpu, 0);
            sub_flags(cpu, cpu.eax, cpu.ebx, 32);
            if cpu.eax == cpu.ebx {
                cpu.ebx = pop(cpu, mem)?;
                return leave_focus(cpu, mem);
            }
            let held = mem.u32(cpu.esi.wrapping_add(0x1c))?;
            sub_flags(cpu, held, cpu.ebx, 32);
            push(cpu, mem, cpu.edi)?;
            if held == cpu.ebx {
                cpu.ecx = mem.u32(0x54_d5b8)?;
                let since = mem.u32(cpu.esi.wrapping_add(0x50))?;
                sub_flags(cpu, cpu.ecx, since, 32);
                cpu.ecx = cpu.ecx.wrapping_sub(since);
                sub_flags(cpu, cpu.ecx, 1, 32);
                if cpu.ecx <= 1 {
                    push(cpu, mem, 0xd)?;
                    cpu.ecx = pop(cpu, mem)?;
                    cpu.eax = logic(cpu, 0);
                    cpu.edi = local(cpu, -0x34);
                    rep_stosd(cpu, mem)?;
                    mem.set_u32(local(cpu, -0x34), 4)?;
                    set_half(mem, local(cpu, -0x28), 1)?;
                    mem.set_u32(local(cpu, -0x20), cpu.ebx)?;
                    return send_focus(cpu, mem);
                }
            }
            push(cpu, mem, 1)?;
            call(cpu, mem, 0x24_bd3b, 0x24_ad68)
        }
        0x24_ad68 => {
            cpu.xmm[0] = [0; 16];
            cpu.edx = cpu.eax;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, 0xd)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.edi = local(cpu, -0x34);
            rep_stosd(cpu, mem)?;
            mem.set_u32(local(cpu, -0x34), 4)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0xc))?;
            mem.set_u32(local(cpu, -0x30), cpu.eax)?;
            cpu.eax = set_word(cpu.eax, half(mem, cpu.edx.wrapping_add(8))?);
            set_half(mem, local(cpu, -0x2c), cpu.eax)?;
            event_words(cpu, mem, cpu.ebx)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
            for offset in [-8, -0xc, -0x10] {
                store_ss(cpu, mem, local(cpu, offset), 0)?;
            }
            load_ss(cpu, mem, 0, 0x45_dbc0)?;
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            store_ss(cpu, mem, local(cpu, -4), 0)?;
            send_focus(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave_focus(cpu, mem)
        }
    }
}

fn send_focus(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = local(cpu, -0x34);
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = cpu.esi;
    virtual_call(cpu, mem, cpu.eax, 0x14, 0x24_add3)
}

fn leave_focus(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    ret(cpu, mem, 0)
}

fn update_child_bitmaps(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x24_add8 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0x10))?;
            logic(cpu, cpu.edi);
            if cpu.edi != 0 {
                let kind = mem.u32(cpu.edi.wrapping_add(4))?;
                sub_flags(cpu, kind, 1, 32);
                if kind == 1 {
                    cpu.eax = mem.u32(cpu.edi)?;
                    push(cpu, mem, cpu.esi)?;
                    cpu.ecx = cpu.edi;
                    return virtual_call(cpu, mem, cpu.eax, 0x54, 0x24_adee);
                }
            }
            bitmaps_done(cpu, mem)
        }
        0x24_adee => {
            if zero8(cpu, cpu.eax) {
                push(cpu, mem, cpu.esi)?;
                return call(cpu, mem, 0x24_c40b, 0x24_adfc);
            }
            cpu.edx = logic(cpu, 0);
            first_child(cpu, mem)
        }
        0x24_adfc => {
            // `neg al; sbb eax,eax; inc eax; inc eax`.
            let al = cpu.eax & 0xff;
            sub_flags(cpu, 0, al, 8);
            let carry = u32::from(al != 0);
            sub_flags(cpu, 0, carry, 32);
            cpu.eax = 0u32.wrapping_sub(carry);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.edx = cpu.eax;
            first_child(cpu, mem)
        }
        0x24_ae22 => each_child(cpu, mem),
        0x24_ae16 if !zero8(cpu, cpu.eax) => call(cpu, mem, 0x2b_0a14, 0x24_ae1f),
        _ => {
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
            each_child(cpu, mem)
        }
    }
}

fn first_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x14))?;
    each_child(cpu, mem)
}

/// Walks the children from ECX, asking each of kind 8 about its bitmap.
fn each_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    for _ in 0..256 {
        logic(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            return bitmaps_done(cpu, mem);
        }
        let kind = mem.u32(cpu.ecx.wrapping_add(4))?;
        sub_flags(cpu, kind, 8, 32);
        if kind == 8 {
            cpu.eax = cpu.ecx;
            return call(cpu, mem, 0x2b_0a57, 0x24_ae16);
        }
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    }
    Ok(TransferAbi::resume(0x24_ae22))
}

fn bitmaps_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

fn send_signal(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x24_ae28 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.eax)?;
    } else {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(4))?;
    }
    logic(cpu, cpu.esi);
    if cpu.esi == 0 {
        cpu.esi = pop(cpu, mem)?;
        return ret(cpu, mem, 0);
    }
    // Each node is 4 bytes into its slot object.
    cpu.eax = cpu.esi.wrapping_sub(4);
    cpu.ecx = logic(cpu, cpu.eax);
    cpu.eax = mem.u32(cpu.ecx)?;
    virtual_call(cpu, mem, cpu.eax, 0, 0x24_ae3c)
}

// Text blocks.

fn construct_for_controller(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x25_371e {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        // The controller's bit, or no bits for controller -1.
        cpu.edx = 1u32.wrapping_shl(cpu.ecx);
        cpu.eax = if cpu.ecx == u32::MAX { 0 } else { u32::MAX };
        cpu.eax = logic(cpu, cpu.eax & cpu.edx);
        pushes(cpu, mem, &[cpu.eax, 6])?;
        cpu.eax = pop(cpu, mem)?;
        return call(cpu, mem, 0x22_e27b, 0x25_3738);
    }
    text_vtable(cpu, mem)?;
    ret(cpu, mem, 0)
}

fn construct_text(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x25_3746 {
        push(cpu, mem, cpu.esi)?;
        let mask = mem.u32(cpu.esp.wrapping_add(8))?;
        push(cpu, mem, mask)?;
        cpu.esi = cpu.eax;
        push(cpu, mem, 6)?;
        cpu.eax = pop(cpu, mem)?;
        return call(cpu, mem, 0x22_e27b, 0x25_3755);
    }
    text_vtable(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// The tail both text constructors share.
fn text_vtable(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let id = cpu.esi.wrapping_add(0x70);
    mem.u32(id)?;
    mem.set_u32(id, 0)?;
    logic(cpu, 0);
    mem.set_u32(cpu.esi, 0x45_a5e0)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    Ok(())
}

fn setup_from_block(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3765 => {
            frame(cpu, mem, 0x218)?;
            cpu.edx = mem.u32(local(cpu, 8))?;
            pushes(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
            call(cpu, mem, 0x22_eeee, 0x25_3779)
        }
        0x25_3779 => read_block(cpu, mem),
        0x25_37f8 => {
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
            cpu.ecx = mem.u32(local(cpu, 8))?;
            let flags = mem.u32(local(cpu, -4))?;
            pushes(cpu, mem, &[u32::MAX, flags])?;
            mem.set_u32(cpu.ecx.wrapping_add(0x20), cpu.eax)?;
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x20))?;
            let wrap = mem.u32(local(cpu, -8))?;
            pushes(cpu, mem, &[u32::MAX, wrap])?;
            mem.set_u32(cpu.ecx.wrapping_add(0x24), cpu.eax)?;
            cpu.eax = local(cpu, -0x18);
            push(cpu, mem, cpu.eax)?;
            let font = mem.u32(local(cpu, 0xc))?;
            push(cpu, mem, font)?;
            cpu.eax = local(cpu, -0x218);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_3824)
        }
        0x25_3824 => {
            cpu.ebx = cpu.eax;
            call(cpu, mem, 0x22_cd0a, 0x25_382b)
        }
        0x25_382b => {
            cpu.eax = mem.u32(local(cpu, 0x10))?;
            let flags = mem.u8(cpu.eax)?;
            logic(cpu, u32::from(flags & 8));
            if flags & 8 != 0 {
                return call(cpu, mem, 0x14_8350, 0x25_3838);
            }
            cpu.edi = mem.u32(local(cpu, 8))?;
            commit_block(cpu, mem)
        }
        0x25_3838 => {
            cpu.edi = mem.u32(local(cpu, 8))?;
            cpu.ebx = cpu.eax;
            interface(cpu, mem, 0x25_3844)
        }
        0x25_3844 => {
            cpu.esi = set_word(cpu.esi, half(mem, cpu.eax.wrapping_add(0x14))?);
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = cpu.edi;
            cpu.esi |= 4;
            logic_flags(cpu, cpu.esi as u16 as i16 as u32);
            virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_3853)
        }
        0x25_3853 => {
            logic(cpu, cpu.ebx);
            set_half(mem, cpu.eax.wrapping_add(0x14), cpu.esi)?;
            if cpu.ebx == 0 {
                return interface(cpu, mem, 0x25_387d);
            }
            load_ss(cpu, mem, 0, cpu.ebx.wrapping_add(0x4c))?;
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = cpu.edi;
            store_ss(cpu, mem, local(cpu, 8), 0)?;
            virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_386c)
        }
        0x25_386c => {
            load_ss(cpu, mem, 0, local(cpu, 8))?;
            store_ss(cpu, mem, cpu.eax.wrapping_add(0x20), 0)?;
            interface(cpu, mem, 0x25_387d)
        }
        0x25_387d => {
            let at = cpu.eax.wrapping_add(0x3c);
            half(mem, at)?;
            set_half(mem, at, 0)?;
            logic(cpu, 0);
            commit_block(cpu, mem)
        }
        0x25_388e => {
            let font = mem.u32(local(cpu, 0xc))?;
            push(cpu, mem, font)?;
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, cpu.edx, 8, 0x25_3898)
        }
        0x25_3898 => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x13_ee20, 0x25_389f)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 0xc)
        }
    }
}

/// Copies the block's flags, justification and rectangle out, then asks for
/// its string.
fn read_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = mem.u32(local(cpu, 0x10))?;
    mem.set_u32(local(cpu, -0xc), cpu.eax)?;
    cpu.eax = set_word(cpu.eax, half(mem, local(cpu, 0xc))?);
    set_half(mem, cpu.edx.wrapping_add(0xa), cpu.eax)?;
    cpu.eax = signed_half(mem, cpu.ebx.wrapping_add(6))?;
    mem.set_u32(cpu.edx.wrapping_add(0x70), cpu.eax)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.eax = logic(cpu, 0);
    cpu.esi = logic(cpu, 0);
    cpu.eax = inc(cpu, cpu.eax);
    logic_flags(cpu, (cpu.eax & cpu.ecx) as u8 as i8 as u32);
    set_half(mem, local(cpu, -0x218), cpu.esi)?;
    mem.set_u32(local(cpu, -8), cpu.esi)?;
    if cpu.ecx & 1 != 0 {
        mem.set_u32(local(cpu, -4), cpu.esi)?;
    } else {
        // 1 for flag bit 1, else 2; EAX is 1 again after.
        let justify = if cpu.ecx & 2 != 0 { 1 } else { 2 };
        mem.set_u32(local(cpu, -4), justify)?;
    }
    let wrap = cpu.ecx & 4;
    logic_flags(cpu, wrap);
    if wrap != 0 {
        mem.set_u32(local(cpu, -8), cpu.eax)?;
    }
    cpu.ecx = set_word(cpu.ecx, half(mem, cpu.ebx.wrapping_add(4))?);
    cpu.ecx = set_word(cpu.ecx, (cpu.ecx as u16).wrapping_sub(1));
    set_half(mem, cpu.edx.wrapping_add(0x68), cpu.ecx)?;
    cpu.ecx = set_word(cpu.ecx, half(mem, cpu.ebx.wrapping_add(0x28))?);
    set_half(mem, cpu.edx.wrapping_add(0x6a), cpu.ecx)?;
    let font = mem.u8(cpu.ebx)?;
    logic_flags(cpu, u32::from(font & 8));
    if font & 8 == 0 {
        cpu.eax = signed_half(mem, cpu.ebx.wrapping_add(0xa))?;
    }
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x24))?;
    cpu.esi = cpu.ebx.wrapping_add(0x10);
    cpu.edi = local(cpu, -0x18);
    movsd(cpu, mem, 2)?;
    mem.set_u32(local(cpu, 0xc), cpu.eax)?;
    cpu.eax = mem.u32(local(cpu, -0xc))?;
    movsd(cpu, mem, 1)?;
    cpu.esi = local(cpu, -0x218);
    call(cpu, mem, 0x23_0134, 0x25_37f8)
}

/// `mov eax, [edi]; mov ecx, edi; call [eax+0x3c]`: the text interface.
fn interface(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ecx = cpu.edi;
    virtual_call(cpu, mem, cpu.eax, 0x3c, resume)
}

fn commit_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    interface(cpu, mem, 0x25_388e)
}

fn setup_without_block(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc != 0x25_38a6 {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        leave(cpu, mem)?;
        return ret(cpu, mem, 0xc);
    }
    // A text block reference built at `ebp-0x2c`.
    frame(cpu, mem, 0x2c)?;
    let at = local(cpu, -0x26);
    half(mem, at)?;
    set_half(mem, at, 0)?;
    logic(cpu, 0);
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.ecx as i16 as u32;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(local(cpu, -0x2c), cpu.ecx)?;
    cpu.ecx = set_word(cpu.ecx, half(mem, local(cpu, 0xc))?);
    set_half(mem, local(cpu, -0x28), cpu.ecx)?;
    cpu.ecx = set_word(cpu.ecx, half(mem, local(cpu, 0x10))?);
    cpu.esi = cpu.edx;
    cpu.edi = local(cpu, -0x20);
    movsd(cpu, mem, 4)?;
    let string = local(cpu, -8);
    mem.u32(string)?;
    mem.set_u32(string, u32::MAX)?;
    logic(cpu, u32::MAX);
    set_half(mem, local(cpu, -0x22), cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(local(cpu, -0xc), cpu.eax)?;
    cpu.eax = local(cpu, -0x2c);
    pushes(cpu, mem, &[cpu.eax, u32::MAX])?;
    let widget = mem.u32(local(cpu, 8))?;
    push(cpu, mem, widget)?;
    mem.set_u32(local(cpu, -0x10), cpu.ecx)?;
    call(cpu, mem, 0x25_3765, 0x25_38ef)
}

fn render(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_38f5 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x74);
            sub_flags(cpu, cpu.esp, 0xe8, 32);
            cpu.esp = cpu.esp.wrapping_sub(0xe8);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.ecx;
            load_ss(cpu, mem, 0, cpu.ebx.wrapping_add(0x64))?;
            pushes(cpu, mem, &[cpu.esi, cpu.edi])?;
            cpu.eax = cpu.ebx;
            mem.set_u32(local(cpu, 0x54), cpu.ebx)?;
            store_ss(cpu, mem, local(cpu, 0x58), 0)?;
            call(cpu, mem, 0x22_e9aa, 0x25_3919)
        }
        0x25_3919 => {
            cpu.eax = set_low(cpu.eax, mem.u8(0x54_d59f)?);
            mem.set_u8(local(cpu, 0x73), cpu.eax as u8)?;
            cpu.eax = mem.u32(local(cpu, 0x7c))?;
            cpu.edx = local(cpu, 0x64);
            cpu.esi = local(cpu, 0x60);
            store_ss(cpu, mem, local(cpu, 0x5c), 0)?;
            call(cpu, mem, 0x23_63d4, 0x25_3934)
        }
        0x25_3934 => {
            cpu.eax = local(cpu, 0x68);
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x22_e9c6, 0x25_393e)
        }
        0x25_393e => {
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_3945)
        }
        0x25_3945 => scale(cpu, mem),
        0x25_398b => offset(cpu, mem),
        0x25_39d2 => {
            cpu.ebx = cpu.eax;
            call(cpu, mem, 0x22_cd48, 0x25_39d9)
        }
        0x25_39d9 => {
            cpu.ebx = mem.u32(local(cpu, 0x54))?;
            restore_bounds(cpu, mem)
        }
        0x25_39e3 => {
            cpu.edi = cpu.eax;
            add_flags(cpu, cpu.edi, 8);
            cpu.edi = cpu.edi.wrapping_add(8);
            let fading = mem.u8(local(cpu, 0x73))?;
            sub_flags(cpu, fading.into(), 0, 8);
            cpu.esi = local(cpu, 0x48);
            movsd(cpu, mem, 3)?;
            if fading == 0 {
                return render_done(cpu, mem);
            }
            cpu.ecx = local(cpu, -0x74);
            call(cpu, mem, 0x22_cc8e, 0x25_39fc)
        }
        0x25_39fc => {
            cpu.eax = signed_half(mem, cpu.ebx.wrapping_add(0xa))?;
            let at = local(cpu, -0x30);
            half(mem, at)?;
            set_half(mem, at, 0)?;
            logic(cpu, 0);
            pushes(cpu, mem, &[cpu.eax, 0x45_30bc, 0x10])?;
            cpu.esi = pop(cpu, mem)?;
            cpu.edi = local(cpu, 0x10);
            mem.set_u32(local(cpu, -0x74), 0x45_88b0)?;
            call(cpu, mem, 0x13_fb70, 0x25_3a1d)
        }
        0x25_3a1d => {
            cpu.ecx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            push(cpu, mem, u32::MAX)?;
            cpu.eax = logic(cpu, 0);
            pushes(cpu, mem, &[cpu.eax, u32::MAX, cpu.eax])?;
            let color = mem.u32(0x46_8720)?;
            push(cpu, mem, color)?;
            cpu.ebx = local(cpu, -0x74);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.edi;
            push(cpu, mem, cpu.eax)?;
            call(cpu, mem, 0x22_cd0a, 0x25_3a39)
        }
        0x25_3a39 => {
            cpu.esi = mem.u32(local(cpu, 0x7c))?;
            x87(cpu, mem, 0x25_3a3c, &FLD_58, local(cpu, 0x58))?;
            pushes(cpu, mem, &[cpu.esi, cpu.ecx, cpu.ecx])?;
            float_pair(cpu, mem, [0x25_3a42, 0x25_3a49, 0x25_3a4c])?;
            pushes(cpu, mem, &[cpu.eax, cpu.eax])?;
            call(cpu, mem, 0x22_cd48, 0x25_3a56)
        }
        0x25_3a56 => {
            let color = mem.u32(0x46_86dc)?;
            push(cpu, mem, color)?;
            load_ss(cpu, mem, 0, local(cpu, 0x5c))?;
            cpu.eax = local(cpu, 0x68);
            call(cpu, mem, 0x23_5d69, 0x25_3a69)
        }
        _ => render_done(cpu, mem),
    }
}

/// \x60fld dword [ebp+0x58]\x60.
const FLD_58: [u8; 3] = [0xd9, 0x45, 0x58];

/// \x60fstp [esp+4]; fld [ebp+0x5c]; fstp [esp]\x60 into the two words just
/// pushed, with EAX the rectangle at \x60ebp+0x68\x60. \x60pcs\x60 are the three
/// instructions.
fn float_pair(cpu: &mut CpuAbi, mem: &mut Guest, pcs: [u32; 3]) -> Result<(), Trap> {
    let at = cpu.esp.wrapping_add(4);
    x87(cpu, mem, pcs[0], &[0xd9, 0x5c, 0x24, 4], at)?;
    cpu.eax = local(cpu, 0x68);
    x87(cpu, mem, pcs[1], &[0xd9, 0x45, 0x5c], local(cpu, 0x5c))?;
    x87(cpu, mem, pcs[2], &[0xd9, 0x1c, 0x24], cpu.esp)
}

/// Copies the interface's rectangle and the widget's scale, and multiplies
/// them.
fn scale(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.eax.wrapping_add(8);
    cpu.edi = local(cpu, 0x48);
    movsd(cpu, mem, 2)?;
    cpu.eax = mem.u32(cpu.ebx)?;
    movsd(cpu, mem, 1)?;
    cpu.esi = cpu.ebx.wrapping_add(0x28);
    cpu.edi = local(cpu, 0x30);
    movsd(cpu, mem, 3)?;
    for (from, by, to, pc) in [
        (0x30, 0x48, 0x3c, 0x25_395e),
        (0x34, 0x4c, 0x40, 0x25_396d),
        (0x38, 0x50, 0x44, 0x25_397c),
    ] {
        load_ss(cpu, mem, 0, local(cpu, from))?;
        multiply_ss(cpu, mem, pc, local(cpu, by))?;
        if to == 0x44 {
            cpu.ecx = cpu.ebx;
        }
        store_ss(cpu, mem, local(cpu, to), 0)?;
    }
    virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_398b)
}

/// Moves the bounds to the drawing position, writes the scaled rectangle to
/// the interface and, unless fading, draws.
fn offset(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = cpu.eax;
    for (from, to) in [(0x60, [0x6a, 0x6e]), (0x64, [0x68, 0x6c])] {
        cpu.eax = set_word(cpu.eax, half(mem, local(cpu, from))?);
        for to in to {
            let at = local(cpu, to);
            let a = half(mem, at)?;
            let b = cpu.eax as u16;
            let (value, carry) = a.overflowing_add(b);
            set_half(mem, at, value.into())?;
            // The next rectangle access can fault before ADD EDI replaces these flags.
            logic_flags(cpu, value as i16 as u32);
            let overflow = (!(a ^ b) & (a ^ value) & 0x8000) >> 4;
            cpu.eflags |= u32::from(carry) | u32::from(overflow | ((a ^ b ^ value) & 0x10));
            cpu.eflags_defined |= 0x10;
        }
    }
    add_flags(cpu, cpu.edi, 8);
    cpu.edi = cpu.edi.wrapping_add(8);
    let fading = mem.u8(local(cpu, 0x73))?;
    sub_flags(cpu, fading.into(), 0, 8);
    cpu.esi = local(cpu, 0x3c);
    movsd(cpu, mem, 3)?;
    if fading != 0 {
        return restore_bounds(cpu, mem);
    }
    let text = mem.u32(local(cpu, 0x7c))?;
    push(cpu, mem, text)?;
    x87(cpu, mem, 0x25_39b7, &FLD_58, local(cpu, 0x58))?;
    pushes(cpu, mem, &[cpu.ecx, cpu.ecx])?;
    // \x60mov ecx, ebx\x60 sits between the two stores.
    cpu.ecx = cpu.ebx;
    float_pair(cpu, mem, [0x25_39bf, 0x25_39c5, 0x25_39c8])?;
    pushes(cpu, mem, &[cpu.eax, cpu.eax])?;
    cpu.eax = mem.u32(cpu.ebx)?;
    virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_39d2)
}

/// Writes the unscaled rectangle back to the interface.
fn restore_bounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx)?;
    cpu.ecx = cpu.ebx;
    virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_39e3)
}

fn render_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_flags(cpu, cpu.ebp, 0x74);
    cpu.ebp = cpu.ebp.wrapping_add(0x74);
    leave(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// `fld [ebp-4]; push arguments...; push ecx; fstp [esp]; push eax`, after
/// the widget's height and rectangle.
fn bounds_arguments(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    arguments: &[i32],
    [load, store]: [u32; 2],
) -> Result<(), Trap> {
    x87(cpu, mem, load, &[0xd9, 0x45, 0xfc], local(cpu, -4))?;
    for &offset in arguments {
        let value = mem.u32(local(cpu, offset))?;
        push(cpu, mem, value)?;
    }
    push(cpu, mem, cpu.ecx)?;
    x87(cpu, mem, store, &[0xd9, 0x1c, 0x24], cpu.esp)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = cpu.esi;
    Ok(())
}

/// `mov [ebp-4], xmm0` around the call that fills the rectangle at
/// `ebp-0xc`.
fn bounds_rectangle(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.eax = local(cpu, -0xc);
    cpu.ecx = cpu.esi;
    store_ss(cpu, mem, local(cpu, -4), 0)?;
    call(cpu, mem, 0x22_e9c6, resume)
}

fn caret_bounds(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3a73 => {
            frame(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x22_e9aa, 0x25_3a81)
        }
        0x25_3a81 => bounds_rectangle(cpu, mem, 0x25_3a90),
        0x25_3a90 => {
            bounds_arguments(cpu, mem, &[0x10, 0xc, 8], [0x25_3a90, 0x25_3a9d])?;
            virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_3aa8)
        }
        0x25_3aa8 => {
            cpu.ebx = cpu.eax;
            call(cpu, mem, 0x22_d0e3, 0x25_3aaf)
        }
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            ret(cpu, mem, 0xc)
        }
    }
}

fn text_bounds(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3ab4 => {
            frame(cpu, mem, 0xc)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x22_e9aa, 0x25_3ac1)
        }
        0x25_3ac1 => bounds_rectangle(cpu, mem, 0x25_3ad0),
        0x25_3ad0 => {
            bounds_arguments(cpu, mem, &[0xc, 8], [0x25_3ad0, 0x25_3ada])?;
            virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_3ae5)
        }
        0x25_3ae5 => call(cpu, mem, 0x22_d108, 0x25_3aea),
        _ => {
            leave(cpu, mem)?;
            ret(cpu, mem, 8)
        }
    }
}

/// `mov eax, [esi]; mov ecx, esi; call [eax+0x3c]`.
fn own_interface(cpu: &mut CpuAbi, mem: &mut Guest, object: u32, resume: u32) -> Outcome {
    cpu.eax = mem.u32(object)?;
    cpu.ecx = object;
    virtual_call(cpu, mem, cpu.eax, 0x3c, resume)
}

fn set_if_precached(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3af2 => own_interface(cpu, mem, cpu.esi, 0x25_3af9),
        0x25_3af9 => {
            let font = mem.u32(cpu.eax.wrapping_add(4))?;
            push(cpu, mem, font)?;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(8))?;
            call(cpu, mem, 0x13_ee20, 0x25_3b05)
        }
        0x25_3b05 if !zero8(cpu, cpu.eax) => own_interface(cpu, mem, cpu.esi, 0x25_3b10),
        0x25_3b10 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = cpu.eax;
            Ok(TransferAbi::jump(mem.u32(cpu.edx.wrapping_add(4))?))
        }
        _ => ret(cpu, mem, 4),
    }
}

/// The 0x200-byte string both string setters build at `ebp-0x200`; false
/// when there is nothing to set.
fn has_string_id(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    frame(cpu, mem, 0x200)?;
    let id = mem.u32(local(cpu, 8))?;
    sub_flags(cpu, id, u32::MAX, 32);
    Ok(id != u32::MAX)
}

fn leave_with(cpu: &mut CpuAbi, mem: &mut Guest, bytes: u32) -> Outcome {
    leave(cpu, mem)?;
    ret(cpu, mem, bytes)
}

/// `and word [ebp-0x200], 0`.
fn empty_string(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let at = local(cpu, -0x200);
    half(mem, at)?;
    set_half(mem, at, 0)?;
    logic(cpu, 0);
    Ok(())
}

fn set_id_if_precached(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3b65 => {
            if !has_string_id(cpu, mem)? {
                return leave_with(cpu, mem, 4);
            }
            cpu.edx = cpu.edi;
            call(cpu, mem, 0x22_eeee, 0x25_3b7b)
        }
        0x25_3b7b => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return leave_with(cpu, mem, 4);
            }
            cpu.ecx = mem.u32(local(cpu, 8))?;
            empty_string(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = local(cpu, -0x200);
            call(cpu, mem, 0x23_0134, 0x25_3b96)
        }
        0x25_3b96 => own_interface(cpu, mem, cpu.edi, 0x25_3b9d),
        0x25_3b9d => {
            let font = mem.u32(cpu.eax.wrapping_add(4))?;
            push(cpu, mem, font)?;
            cpu.ecx = local(cpu, -0x200);
            call(cpu, mem, 0x13_ee20, 0x25_3bab)
        }
        0x25_3bab => {
            let cached = !zero8(cpu, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            if !cached {
                return leave_with(cpu, mem, 4);
            }
            own_interface(cpu, mem, cpu.edi, 0x25_3bb7)
        }
        0x25_3bb7 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = local(cpu, -0x200);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, cpu.edx, 4, 0x25_3bc5)
        }
        _ => leave_with(cpu, mem, 4),
    }
}

fn set_button_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3bc9 => {
            frame(cpu, mem, 0x200)?;
            call(cpu, mem, 0x14_8350, 0x25_3bd7)
        }
        0x25_3bd7 => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return leave_with(cpu, mem, 0);
            }
            empty_string(cpu, mem)?;
            cpu.eax = local(cpu, -0x200);
            push(cpu, mem, cpu.eax)?;
            call(cpu, mem, 0x14_96f6, 0x25_3bef)
        }
        0x25_3bef => own_interface(cpu, mem, cpu.edi, 0x25_3bf6),
        0x25_3bf6 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = local(cpu, -0x200);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, cpu.edx, 4, 0x25_3c04)
        }
        _ => leave_with(cpu, mem, 0),
    }
}

fn block_reference(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3c06 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edx = cpu.esi;
            call(cpu, mem, 0x22_eeee, 0x25_3c0e)
        }
        0x25_3c0e => {
            cpu.edi = logic(cpu, 0);
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                return call(cpu, mem, 0x22_f899, 0x25_3c19);
            }
            answer_block(cpu, mem)
        }
        _ => {
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                let index = half(mem, cpu.esi.wrapping_add(0xa))?;
                cpu.ecx = set_word(cpu.ecx, index);
                logic_flags(cpu, index as i16 as u32);
                if index as i16 >= 0 {
                    cpu.ecx = index as u32;
                    let count = mem.u32(cpu.eax.wrapping_add(0x1c))?;
                    sub_flags(cpu, cpu.ecx, count, 32);
                    if (cpu.ecx as i32) < count as i32 {
                        imul(cpu, 0x2c);
                        let base = mem.u32(cpu.eax.wrapping_add(0x20))?;
                        add_flags(cpu, cpu.ecx, base);
                        cpu.ecx = cpu.ecx.wrapping_add(base);
                        cpu.edi = cpu.ecx;
                    }
                }
            }
            answer_block(cpu, mem)
        }
    }
}

/// `imul ecx, ecx, factor`: CF and OF say the signed product was cut; the
/// other status flags are undefined, and zero.
fn imul(cpu: &mut CpuAbi, factor: i32) {
    let product = i64::from(cpu.ecx as i32) * i64::from(factor);
    let cut = i64::from(product as i32) != product;
    cpu.ecx = product as u32;
    cpu.eflags = cpu.eflags & !STATUS | u32::from(cut) * 0x801;
    cpu.eflags_defined = cpu.eflags_defined & !STATUS | 0x801;
}

fn answer_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

fn set_from_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x25_3c3a => {
            cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            call(cpu, mem, 0x22_eeee, 0x25_3c46)
        }
        0x25_3c46 => {
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                return call(cpu, mem, 0x22_f871, 0x25_3c4f);
            }
            list_done(cpu, mem)
        }
        0x25_3c4f => {
            if let Some(entry) = list_string(cpu, mem)? {
                let id = mem.u32(entry)?;
                push(cpu, mem, id)?;
                cpu.edi = mem.u32(cpu.esp.wrapping_add(0xc))?;
                return call(cpu, mem, 0x25_3b1a, 0x25_3c87);
            }
            list_done(cpu, mem)
        }
        _ => list_done(cpu, mem),
    }
}

/// String `edi` of list `esi` of the tag in EAX, if there is one; its
/// address is left in EAX.
fn list_string(cpu: &mut CpuAbi, mem: &Guest) -> Result<Option<u32>, GuestFault> {
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(None);
    }
    logic(cpu, cpu.esi);
    if (cpu.esi as i32) < 0 {
        return Ok(None);
    }
    let lists = mem.u32(cpu.eax.wrapping_add(0x30))?;
    sub_flags(cpu, cpu.esi, lists, 32);
    if cpu.esi as i32 >= lists as i32 {
        return Ok(None);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x34))?;
    cpu.ecx = cpu.esi.wrapping_mul(3);
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(None);
    }
    logic(cpu, cpu.edi);
    if (cpu.edi as i32) < 0 {
        return Ok(None);
    }
    let count = mem.u32(cpu.eax.wrapping_add(4))?;
    sub_flags(cpu, cpu.edi, count, 32);
    if cpu.edi as i32 >= count as i32 {
        return Ok(None);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.eax = cpu.eax.wrapping_add(cpu.edi.wrapping_mul(4));
    logic(cpu, cpu.eax);
    Ok((cpu.eax != 0).then_some(cpu.eax))
}

fn list_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

#[cfg(test)]
mod tests;
