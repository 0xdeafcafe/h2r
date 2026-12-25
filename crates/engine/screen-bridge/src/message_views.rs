//! The rest of the UI entry paths of the Live message, voice recorder,
//! invite beeper and feedback screens: constructors, teardown, menu routing,
//! widget updates and the recorder's buttons. Sending, answering and deleting
//! messages, feedback submission and download processing stay lifted, and
//! every call stays a guest call.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.
//!
//! The caller publishes floating-point events after the memory borrow ends.

mod beeper;
mod display;
mod feedback;
mod recorder;
mod send;

use send::{clear, list_rows, row_type};

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    SIMD_EXCEPTION, Site, X87_EXCEPTION, X87_UNMODELLED, add_flags, byte, call, dec, inc_flags,
    leave, logic_flags, pop_at, push_at, read, ret, set_al, set_byte, set_word, site, stack,
    sub_flags, test, word, write, zero,
};
use x87::abi::{self as fp, arith_op, src_kind, status};

#[cfg(test)]
mod tests;

type Out = Result<TransferAbi, GuestFault>;
/// A float step: `Some` is a signal for the body to return.
type Step = Result<Option<TransferAbi>, GuestFault>;

/// Every fixed callee and tail target, with the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 89] = [
    (0x02_0670, 0x10),
    (0x03_18d0, 0x10),
    (0x05_3580, 0),
    (0x05_36b0, 0),
    (0x05_37b0, 0),
    (0x05_37f0, 4),
    (0x05_38e0, 8),
    (0x05_3940, 0),
    (0x05_3970, 4),
    (0x05_39a0, 0xc),
    (0x05_39e0, 0),
    (0x06_3d00, 4),
    (0x06_b5d0, 0),
    (0x06_b640, 0),
    (0x06_c7e0, 0),
    (0x08_c150, 0x14),
    (0x08_c540, 0),
    (0x08_e750, 0xc),
    (0x08_e950, 4),
    (0x13_da70, 0xc),
    (0x13_fc90, 0),
    (0x14_73d0, 0),
    (0x14_74e8, 0),
    (0x14_7f6d, 0),
    (0x14_80ff, 0),
    (0x14_887e, 0),
    (0x14_9f49, 0x10),
    (0x16_b790, 0),
    (0x16_b7a0, 0),
    (0x16_b840, 0),
    (0x16_bae0, 0),
    (0x19_06da, 0),
    (0x19_acc6, 4),
    (0x19_b5af, 0x1c),
    (0x19_b8b1, 0),
    (0x1a_2c81, 0),
    (0x1a_47fd, 4),
    (0x1a_480d, 8),
    (0x22_3af0, 0),
    (0x22_3b20, 0),
    (0x22_3b60, 0),
    (0x22_e315, 0),
    (0x22_e335, 0),
    (0x22_e391, 0),
    (0x22_e957, 4),
    (0x22_edb8, 0xc),
    (0x22_eeee, 0),
    (0x22_f092, 0),
    (0x22_f4cd, 0),
    (0x22_f5ca, 0x10),
    (0x22_f672, 0),
    (0x22_f8df, 0),
    (0x23_0265, 0),
    (0x23_0451, 0x14),
    (0x23_6299, 0),
    (0x23_8c21, 0xc),
    (0x23_8f11, 0),
    (0x24_bb00, 4),
    (0x24_c0c4, 0),
    (0x25_3b1a, 4),
    (0x2b_0a14, 0),
    (0x2b_73dd, 0xc),
    (0x2b_7da6, 4),
    (0x2b_7de4, 0),
    (0x2b_7e69, 4),
    (0x2b_7fc5, 0),
    (0x2b_868e, 0xc),
    (0x2b_8a89, 4),
    (0x2c_6aa5, 4),
    (0x2c_6b65, 0),
    (0x2c_6ea7, 4),
    (0x2c_6fcf, 4),
    (0x2c_6fe5, 4),
    (0x2c_702e, 4),
    (0x2c_705c, 4),
    (0x2c_7089, 4),
    (0x2c_70e7, 4),
    (0x2c_7142, 4),
    (0x2c_7165, 0),
    (0x2c_71a0, 0),
    (0x2c_7215, 0),
    (0x2c_74f9, 0),
    (0x2c_77fe, 0),
    (0x2c_788a, 0),
    (0x2c_8f36, 8),
    (0x2c_95ac, 0),
    (0x2c_9609, 0),
    (0x2c_9677, 0),
    (0x2c_974c, 0),
];

/// Code handed on as a pointer: item constructors and destructors, row and
/// button handlers, confirmation callbacks and loaders.
pub(crate) const REFERENCES: [u32; 19] = [
    0x14_750b, 0x24_abae, 0x2b_7152, 0x2b_7162, 0x2b_7173, 0x2b_7184, 0x2b_7195, 0x2b_7d40,
    0x2b_89ee, 0x2b_8acd, 0x2b_8add, 0x2b_8aed, 0x2c_712a, 0x2c_72f0, 0x2c_9012, 0x2c_983f,
    0x2c_988f, 0x2c_98b7, 0x2c_98e1,
];

#[rustfmt::skip]
pub(crate) const SITES: [Site; 36] = [
    site(0x2b739a, 67, 0xa85bff96526b7545, beeper::beeper_load, &[0x2b73a6, 0x2b73c0, 0x2b73d6]),
    site(0x2b73dd, 45, 0xcc8fb102839c8102, beeper::beeper_new, &[0x2b73f6]),
    site(0x2b740a, 86, 0xa8db7de395bd8a5b, beeper::beeper_open, &[0x2b741d, 0x2b744a, 0x2b7451, 0x2b7459]),
    site(0x2b7460, 14, 0x9e84c1114069cac7, beeper::set_sender, &[]),
    site(0x2b746e, 29, 0xbeb4dca6f7fb4346, beeper::set_icon, &[0x2b7479, 0x2b7488]),
    site(0x2b748b, 56, 0xd33b9c22c8b3a4bb, beeper::beeper_update, &[0x2b7494, 0x2b74ad, 0x2b74b8, 0x2b74c0]),
    site(0x2b7b48, 290, 0xdb05e440b9419916, send::send_list_new, &[0x2b7b56, 0x2b7b74, 0x2b7bef, 0x2b7bf7, 0x2b7bfe, 0x2b7c03, 0x2b7c0f, 0x2b7c2f, 0x2b7c46, 0x2b7c62]),
    site(0x2b7d40, 102, 0xa7684a7146cc9d47, send::send_selected, &[0x2b7d4a, 0x2b7d58, 0x2b7d80, 0x2b7d8d, 0x2b7d98, 0x2b7da2]),
    site(0x2b7da6, 62, 0x71fdb3db00eb8b86, send::add_text, &[0x2b7dcd, 0x2b7ddf]),
    site(0x2b7de4, 133, 0xe45bba45adcf8f3c, send::add_voice, &[0x2b7df4, 0x2b7e1d, 0x2b7e23, 0x2b7e67]),
    site(0x2b81cb, 338, 0xd0e504a26e014db6, send::send_update, &[0x2b81df, 0x2b81ed, 0x2b81fd, 0x2b8277, 0x2b8283, 0x2b8291, 0x2b82dc, 0x2b82e3, 0x2b8306, 0x2b8316]),
    site(0x2b862d, 67, 0x9aebfdbbf11cb5bf, feedback::feedback_drop, &[0x2b8651, 0x2b8669, 0x2b866e]),
    site(0x2b86fa, 471, 0x01201083242ee09c, feedback::feedback_new, &[0x2b8711, 0x2b872f, 0x2b8761, 0x2b8783, 0x2b87a6, 0x2b87ae, 0x2b87c5, 0x2b87e0, 0x2b87f7, 0x2b880e, 0x2b8825, 0x2b883c, 0x2b8853, 0x2b8870, 0x2b888e, 0x2b88aa, 0x2b88c6]),
    site(0x2b88d1, 144, 0xdba6b1f5166d162c, feedback::feedback_format, &[0x2b88e7, 0x2b88f4, 0x2b895b]),
    site(0x2b8a89, 68, 0x24644fc662c225e4, feedback::feedback_load, &[0x2b8a95, 0x2b8ab1, 0x2b8ac6]),
    site(0x2b8acd, 16, 0xce768e6357962a43, feedback::feedback_loader, &[0x2b8ad9]),
    site(0x2b8add, 16, 0x7c5d9a9916dec34e, feedback::feedback_loader, &[0x2b8ae9]),
    site(0x2b8aed, 16, 0x350e7f5f208e7f81, feedback::feedback_loader, &[0x2b8af9]),
    site(0x2b8afd, 29, 0x9cab726b3d781d46, feedback::feedback_load_function, &[]),
    site(0x2c6b65, 627, 0x7dbeaad5f264c755, display::set_current_message, &[0x2c6ba1, 0x2c6bb4, 0x2c6be9, 0x2c6c04, 0x2c6c20, 0x2c6c3d, 0x2c6c5a, 0x2c6c77, 0x2c6c94, 0x2c6cbf, 0x2c6ceb, 0x2c6d03, 0x2c6d20, 0x2c6d3d, 0x2c6d54, 0x2c6d6a, 0x2c6d74]),
    site(0x2c6ecf, 181, 0xb9d27bd5afbae97e, display::message_selected, &[0x2c6f0d, 0x2c6f17, 0x2c6f23, 0x2c6f2f, 0x2c6f39, 0x2c6f45, 0x2c6f4f, 0x2c6f56, 0x2c6f62, 0x2c6f71, 0x2c6f7d]),
    site(0x2c712a, 24, 0x5c8b7ecbab80128f, display::confirm_quit, &[0x2c713d]),
    site(0x2c7165, 59, 0x9cdc7ace2efd0ed8, display::accept_invite, &[0x2c7196, 0x2c719f]),
    site(0x2c7224, 153, 0xad198b8f194212ab, display::display_new, &[0x2c7244, 0x2c7253]),
    site(0x2c7346, 102, 0xa08fa507902e3b7e, display::post_initialize, &[0x2c7360, 0x2c7366, 0x2c7378, 0x2c737d, 0x2c7384, 0x2c738b, 0x2c7391, 0x2c739e, 0x2c73a8]),
    site(0x2c73ac, 100, 0x994922f2de3f9e9c, display::dispose, &[0x2c73c1, 0x2c73c8, 0x2c73cf, 0x2c73dc, 0x2c73ee, 0x2c7403]),
    site(0x2c7410, 233, 0x5f502313c1c97d08, display::display_update, &[0x2c7426, 0x2c7463, 0x2c7468, 0x2c7474, 0x2c748b, 0x2c74a0, 0x2c74df, 0x2c74e8, 0x2c74f5]),
    site(0x2c788a, 480, 0xb48a7cadc63155c3, display::display_next, &[0x2c78a0, 0x2c78e0, 0x2c78ea, 0x2c7918, 0x2c7933, 0x2c7944, 0x2c795c, 0x2c7a42, 0x2c7a4b, 0x2c7a5f]),
    site(0x2c9054, 315, 0x4fc0ebfd4012dd6e, recorder::recorder_new, &[0x2c906b, 0x2c90b2, 0x2c90c2, 0x2c90d2, 0x2c90e2, 0x2c90f2]),
    site(0x2c91ad, 216, 0x315a88672fb7525b, recorder::recorder_drop, &[0x2c91ca, 0x2c91f4, 0x2c9208, 0x2c921c, 0x2c9230, 0x2c9244, 0x2c924f, 0x2c925a, 0x2c9265, 0x2c9270, 0x2c927b, 0x2c9282]),
    site(0x2c9285, 290, 0x8ac6c64806ff081d, recorder::recorder_open, &[0x2c929b, 0x2c92fc, 0x2c9303, 0x2c9317, 0x2c931e, 0x2c9324, 0x2c9331, 0x2c933b, 0x2c934c, 0x2c935d, 0x2c936e, 0x2c937f, 0x2c9390, 0x2c9397, 0x2c93a0]),
    site(0x2c9482, 127, 0x7ef550bda157689f, recorder::progress, &[0x2c9493]),
    site(0x2c9532, 122, 0x36fd8d9c63cf75e8, recorder::record, &[0x2c957b, 0x2c95a8]),
    site(0x2c95ac, 93, 0x28d1c4687d5b63a1, recorder::record_stop, &[0x2c95c3, 0x2c95cb, 0x2c95d0, 0x2c95d7, 0x2c95dd, 0x2c95e9]),
    site(0x2c961d, 90, 0xa43639c64df80ac5, recorder::play, &[0x2c9650, 0x2c9671]),
    site(0x2c988f, 40, 0x441ccd840d5d4bf4, recorder::done_selected, &[0x2c98a7, 0x2c98b4]),
];

fn jump(c: &mut CpuAbi, target: u32) -> Out {
    c.eip = target;
    Ok(TransferAbi::jump(target))
}

fn carry(c: &CpuAbi) -> u32 {
    c.eflags & 1
}

fn equal(c: &CpuAbi) -> bool {
    c.eflags & 0x40 != 0
}

fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let out = value >> (32 - count) & 1;
    let result = value << count;
    logic_flags(c, result);
    c.eflags |= out;
    if count == 1 {
        c.eflags |= (result >> 31 ^ out) << 11;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value >> count;
    logic_flags(c, result);
    c.eflags |= value >> (count - 1) & 1;
    if count == 1 {
        c.eflags |= (value >> 31) << 11;
    } else {
        c.eflags_defined &= !0x800;
    }
    result
}

fn test8(c: &mut CpuAbi, value: u8) -> bool {
    logic_flags(c, value as i8 as u32);
    value != 0
}

/// `neg al; sbb al, al; inc al`: one if `AL` was zero. `inc` keeps the
/// carry `neg` set.
fn al_is_zero(c: &mut CpuAbi, value: u8) -> u8 {
    sub_flags(c, 0, value.into(), 8);
    let borrow = carry(c);
    let result = 1 - borrow;
    logic_flags(c, result);
    c.eflags |= borrow | borrow << 4;
    c.eflags_defined |= 0x10;
    result as u8
}

/// `neg eax; sbb eax, eax; and eax, ecx`: `ECX` unless `EAX` was zero.
fn unless_null(c: &mut CpuAbi) {
    sub_flags(c, 0, c.eax, 32);
    let borrow = carry(c);
    sub_flags(c, 0, borrow, 32);
    c.eax = 0u32.wrapping_sub(borrow) & c.ecx;
    logic_flags(c, c.eax);
}

fn step(c: &CpuAbi, size: u32) -> u32 {
    if c.eflags & 0x400 != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

/// `rep stosd`, one store at a time so a fault leaves the progress made.
fn rep_stos(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    while c.ecx != 0 {
        write(c, m, pc, c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(step(c, 4));
        c.ecx -= 1;
    }
    Ok(())
}

fn signal(c: &mut CpuAbi, pc: u32, signal: TransferAbi) -> TransferAbi {
    c.eip = pc;
    signal
}

/// The check a waiting instruction makes before it reads its operand, so a
/// pending exception comes before a page fault.
fn pending(c: &mut CpuAbi, pc: u32) -> Option<TransferAbi> {
    (fp::wait(&c.x87) == status::MF).then(|| signal(c, pc, X87_EXCEPTION))
}

/// Record the instruction at `pc`, and its memory operand if it has one.
fn x87_mark(c: &mut CpuAbi, pc: u32, opcode: u16, operand: Option<u32>) {
    c.x87.instruction_pointer = pc;
    c.x87.instruction_selector = 8;
    c.x87.opcode = opcode;
    if let Some(at) = operand {
        c.x87.data_pointer = at;
        c.x87.data_selector = 0x10;
    }
}

fn x87_signal(c: &mut CpuAbi, pc: u32, code: u32) -> Option<TransferAbi> {
    match code & status::MASK {
        status::MF => Some(signal(c, pc, X87_EXCEPTION)),
        status::UNMODELLED => Some(signal(c, pc, X87_UNMODELLED)),
        _ => None,
    }
}

/// Finish an x87 instruction from its helper's status.
fn x87_done(
    c: &mut CpuAbi,
    pc: u32,
    code: u32,
    opcode: u16,
    operand: Option<u32>,
) -> Option<TransferAbi> {
    let stop = x87_signal(c, pc, code);
    if stop.is_none() {
        x87_mark(c, pc, opcode, operand);
    }
    stop
}

/// `fild; [jnl; fadd]; fmul`: an unsigned count of bytes or ticks, scaled.
/// The caller has tested `ECX`, the same dword.
fn scaled(c: &mut CpuAbi, m: &Guest, fild: u32, fild_op: u16, at: u32, fadd: u32) -> Step {
    if let Some(stop) = pending(c, fild) {
        return Ok(Some(stop));
    }
    let value = read(c, m, fild, at)? as i32;
    let code = fp::ld_int(&mut c.x87, value.into());
    if let Some(stop) = x87_done(c, fild, code, fild_op, Some(at)) {
        return Ok(Some(stop));
    }
    if (c.ecx as i32) < 0
        && let Some(stop) = arith(c, m, fadd, arith_op::ADD, 0x005, 0x45_dbb8)?
    {
        return Ok(Some(stop));
    }
    arith(c, m, fadd + 6, arith_op::MUL, 0x00d, 0x45_e11c)
}

/// `fadd` or `fmul` with a dword operand.
fn arith(c: &mut CpuAbi, m: &Guest, pc: u32, operation: u32, opcode: u16, at: u32) -> Step {
    if let Some(stop) = pending(c, pc) {
        return Ok(Some(stop));
    }
    let bits = read(c, m, pc, at)?;
    let code = fp::arith(&mut c.x87, operation, 0, src_kind::F32, bits.into());
    Ok(x87_done(c, pc, code, opcode, Some(at)))
}

/// `fst`/`fstp dword [at]`. A faulting write leaves the x87 state as it
/// was.
fn store_float(c: &mut CpuAbi, m: &mut Guest, pc: u32, at: u32, pop: bool, opcode: u16) -> Step {
    let (code, store) = fp::st_f32(&c.x87, 0);
    if let Some(stop) = x87_signal(c, pc, code) {
        return Ok(Some(stop));
    }
    // A suppressed store writes nothing and keeps the stack.
    let written = code == status::OK;
    if written {
        write(c, m, pc, at, store.value)?;
    }
    fp::store_commit(&mut c.x87, store.status, pop && written);
    x87_mark(c, pc, opcode, Some(at));
    Ok(None)
}
