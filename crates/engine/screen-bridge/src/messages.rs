//! The widgets and display of the Live message screens and the voice message
//! recorder: loaders, list rows, focus movement, the record, play and done
//! buttons and the meters' state. Calls stay guest calls.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, byte, call, dec, inc_flags, leave, logic_flags, pop_at, push_at, read, ret, set_al,
    set_byte, set_word, site, stack, sub_flags, test, word, write, zero,
};

#[cfg(test)]
mod tests;

type Out = Result<TransferAbi, GuestFault>;

/// Every fixed callee and tail target, with the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 53] = [
    (0x1a_47fd, 4),
    (0x08_eeb0, 0),
    (0x24_bb9c, 0),
    (0x24_c75c, 0xc),
    (0x13_fac0, 0),
    (0x23_0134, 0),
    (0x22_d2ee, 8),
    (0x22_f092, 0),
    (0x03_18d0, 0x10),
    (0x14_74e8, 0),
    (0x24_bb00, 4),
    (0x02_0670, 0x10),
    (0x1a_480d, 8),
    (0x16_b790, 0),
    (0x22_f4cd, 0),
    (0x22_eeee, 0),
    (0x24_c024, 4),
    (0x2c_788a, 0),
    (0x05_3940, 0),
    (0x05_38e0, 8),
    (0x23_6299, 0),
    (0x25_3c8b, 8),
    (0x22_e37f, 0),
    (0x22_ecb4, 4),
    (0x2c_9054, 0xc),
    (0x14_7f6d, 0),
    (0x1a_2c81, 0),
    (0x05_37b0, 0),
    (0x22_e335, 0),
    (0x05_3970, 4),
    (0x22_e391, 0),
    (0x22_edb8, 0xc),
    (0x25_3b1a, 4),
    (0x23_00ea, 4),
    (0x22_e957, 4),
    (0x2c_961d, 4),
    (0x2c_9532, 0),
    (0x2c_95ac, 0),
    (0x22_ed7a, 0),
    (0x08_fa30, 0),
    (0x14_73d0, 0),
    (0x2b_8143, 0xc),
    (0x2b_7c86, 0),
    (0x2b_8045, 8),
    (0x2c_6fbc, 0),
    (0x2c_7a6a, 0),
    (0x2c_9677, 0),
    (0x2c_96ab, 4),
    (0x2c_9609, 0),
    (0x2c_9731, 4),
    (0x2c_974c, 0),
    (0x2c_9438, 0),
    (0x2c_9482, 0),
];

/// Code handed on as a pointer: an item destructor and constructor, the
/// message list's row handler and the send screen's loaders.
pub(crate) const REFERENCES: [u32; 9] = [
    0x14_750b, 0x24_abae, 0x2c_6ecf, 0x2b_8099, 0x2b_80a9, 0x2b_80b9, 0x2b_80c9, 0x2b_80d9,
    0x2b_80e9,
];

// In address order.
#[rustfmt::skip]
pub(crate) const SITES: [Site; 38] = [
    site(0x2b7c86, 82, 0xd866efcae6d1901d, close_send, &[0x2b7ca1, 0x2b7cb8, 0x2b7cd0, 0x2b7cd5]),
    site(0x2b7cd8, 40, 0xd180ea54426b394f, initialize_send, &[0x2b7ce5, 0x2b7cee]),
    site(0x2b7d00, 64, 0x0c4d253a1baf3bb2, format_send_item, &[0x2b7d3c]),
    site(0x2b7fc5, 128, 0x6f52d349cb42766f, set_default_text, &[0x2b7ff0, 0x2b7ffc, 0x2b8008, 0x2b8014, 0x2b8024, 0x2b803a, 0x2b8041]),
    site(0x2b8045, 84, 0x65f4428d45c27ed6, allocate_send, &[0x2b8053, 0x2b806b, 0x2b8092]),
    site(0x2b8099, 16, 0xec63776296bd9ba7, load_send, &[0x2b80a6]),
    site(0x2b80a9, 16, 0xc43fda8a07d77bf2, load_send, &[0x2b80b6]),
    site(0x2b80b9, 16, 0x58c03de572f2be00, load_send, &[0x2b80c6]),
    site(0x2b80c9, 16, 0x33879be6310f9bc9, load_send, &[0x2b80d6]),
    site(0x2b80d9, 16, 0x43f680c391a453fd, load_send, &[0x2b80e6]),
    site(0x2b80e9, 16, 0xb1810a20058c5510, load_send, &[0x2b80f6]),
    site(0x2b80f9, 74, 0x7cf577858dee36e1, send_load_function, &[]),
    site(0x2b81a4, 21, 0xf2643c32ffb8ef7e, dispose_send, &[0x2b81b2, 0x2b81b7]),
    site(0x2b81b9, 18, 0x854167a7758e256c, send_event, &[]),
    site(0x2c6a3a, 67, 0x125b7579e0165909, destroy_list, &[0x2c6a5e, 0x2c6a76, 0x2c6a7b]),
    site(0x2c6aa5, 123, 0x7dcb0c03c4e93ff0, construct_list, &[0x2c6ab1, 0x2c6acf, 0x2c6b05, 0x2c6b0d, 0x2c6b1a]),
    site(0x2c6b20, 69, 0xd80394d7f9f29d13, display_event, &[0x2c6b29, 0x2c6b46, 0x2c6b60]),
    site(0x2c6dd8, 207, 0xb7869d69c73d7fee, format_reply_item, &[0x2c6ea3]),
    site(0x2c6fbc, 19, 0x75eb685fe429259c, play_attachment, &[0x2c6fc4]),
    site(0x2c7215, 15, 0xa96e34bf9d03b6c5, advance_message, &[0x2c721b, 0x2c7222]),
    site(0x2c72f0, 86, 0x398c1c35c3512cf1, compare_messages, &[]),
    site(0x2c7a6a, 49, 0x7f78d05d51602562, play_voice, &[0x2c7a75, 0x2c7a8e]),
    site(0x2c8f36, 26, 0xde89611d903aab34, construct_record_button, &[0x2c8f45]),
    site(0x2c8f56, 94, 0x6c530f3ff26927c7, focus_next, &[0x2c8f77, 0x2c8fa9, 0x2c8fb2]),
    site(0x2c8fb4, 94, 0x652e4ba8dc73d780, focus_previous, &[0x2c8fd5, 0x2c9007, 0x2c9010]),
    site(0x2c9012, 66, 0xc91382b5c6788d1c, load_record, &[0x2c901f, 0x2c903b, 0x2c904c]),
    site(0x2c93a7, 35, 0xcb9213785562aac6, dispose_record, &[0x2c93b3, 0x2c93c0]),
    site(0x2c93ca, 110, 0x5512563e116ff28d, update_record, &[0x2c93e0, 0x2c93e6, 0x2c93f6, 0x2c93fc, 0x2c9425, 0x2c942a, 0x2c942f]),
    site(0x2c9438, 74, 0x5ee2346c05890153, update_button_key, &[0x2c9445, 0x2c9480]),
    site(0x2c9501, 49, 0x9721d25dba81efcc, record_event, &[0x2c9521, 0x2c952d]),
    site(0x2c9609, 20, 0x0a4bcf51e17f095f, recording_stop, &[0x2c9614, 0x2c9619]),
    site(0x2c9677, 52, 0xb436ef2a5a0cca55, playback_end, &[0x2c968f, 0x2c96a6]),
    site(0x2c96ab, 134, 0xb8877728e9fb2c5e, recording_reset, &[0x2c96c1, 0x2c96d3, 0x2c972b]),
    site(0x2c9731, 27, 0xfb4abc473d0c08f3, recording_cancel, &[0x2c973d, 0x2c9746]),
    site(0x2c974c, 243, 0xefbd4f6e48dcb5b4, display_recording_mode, &[0x2c978b, 0x2c97a4, 0x2c97b6, 0x2c97d0, 0x2c97e1, 0x2c9802, 0x2c9813, 0x2c982b, 0x2c983c]),
    site(0x2c983f, 80, 0x621b4e57f9997b4c, record_pressed, &[0x2c9862, 0x2c986b, 0x2c987b, 0x2c988a]),
    site(0x2c98b7, 42, 0xb985585d4c68fc83, play_pressed, &[0x2c98cf, 0x2c98de]),
    site(0x2c98e1, 71, 0x6033a5f049f77b7f, done_pressed, &[0x2c9900, 0x2c9909, 0x2c9916, 0x2c9925]),
];

fn jump(c: &mut CpuAbi, pc: u32, target: u32) -> Out {
    c.eip = pc;
    Ok(TransferAbi::jump(target))
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn test8(c: &mut CpuAbi, value: u8) -> bool {
    logic_flags(c, value as i8 as u32);
    value != 0
}

fn add(c: &mut CpuAbi, value: u32, by: u32) -> u32 {
    crate::callback_abi::add_flags(c, value, by);
    value.wrapping_add(by)
}

/// `shr` by 2 to 31: CF is the last bit out and OF is undefined.
fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value >> count;
    logic_flags(c, result);
    c.eflags = c.eflags & !0x801 | (value >> (count - 1) & 1);
    c.eflags_defined = c.eflags_defined & !0x800 | 1;
    result
}

// The send screen.

fn close_send(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_7c86 => {
            push_at(c, m, pc, c.esi)?;
            c.esi = c.ecx;
            push_at(c, m, 0x2b_7c89, c.edi)?;
            c.edi = c.esi.wrapping_add(0x20c);
            c.eax = read(c, m, 0x2b_7c90, c.edi)?;
            test(c, c.eax);
            write(c, m, 0x2b_7c94, c.esi, 0x45_c068)?;
            if c.eax != 0 {
                return call(c, m, 0x2b_7c9c, 0x08_fa30, 0x2b_7ca1);
            }
        }
        0x2b_7ca1 => {
            write(c, m, pc, c.edi, 0)?;
            logic_flags(c, 0);
        }
        0x2b_7cb8 => {
            push_at(c, m, pc, 0x14_750b)?;
            push_at(c, m, 0x2b_7cbd, 3)?;
            push_at(c, m, 0x2b_7cbf, 0x80)?;
            c.eax = c.esi.wrapping_add(0x88);
            push_at(c, m, 0x2b_7cca, c.eax)?;
            return call(c, m, 0x2b_7ccb, 0x03_18d0, 0x2b_7cd0);
        }
        0x2b_7cd0 => return call(c, m, pc, 0x14_74e8, 0x2b_7cd5),
        _ => {
            c.edi = pop_at(c, m, 0x2b_7cd5)?;
            c.esi = pop_at(c, m, 0x2b_7cd6)?;
            return ret(c, m, 0x2b_7cd7, 0);
        }
    }
    // 0x2b7ca4: the embedded list's base, or null.
    c.eax = c.esi.wrapping_add(0x420);
    c.ecx = c.eax.wrapping_add(4);
    adjust(c);
    call(c, m, 0x2b_7cb3, 0x22_f092, 0x2b_7cb8)
}

/// `neg eax; sbb eax, eax; and eax, ecx`.
fn adjust(c: &mut CpuAbi) {
    sub_flags(c, 0, c.eax, 32);
    let carry = u32::from(c.eax != 0);
    sub_flags(c, 0, carry, 32);
    c.eax = 0_u32.wrapping_sub(carry) & c.ecx;
    logic_flags(c, c.eax);
}

fn initialize_send(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_7cd8 => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2b_7cd9, 0x220)?;
            c.esi = c.ecx;
            call(c, m, 0x2b_7ce0, 0x1a_47fd, 0x2b_7ce5)
        }
        0x2b_7ce5 if test(c, c.eax) => call(c, m, 0x2b_7ce9, 0x08_eeb0, 0x2b_7cee),
        _ => {
            if pc == 0x2b_7ce5 {
                c.eax = zero(c);
            }
            write(c, m, 0x2b_7cf2, c.esi.wrapping_add(0x20c), c.eax)?;
            c.ecx = c.esi;
            c.esi = pop_at(c, m, 0x2b_7cfa)?;
            jump(c, 0x2b_7cfb, 0x24_bb9c)
        }
    }
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn frame(pc: u32, c: &mut CpuAbi, m: &mut Guest, size: u32) -> Result<(), GuestFault> {
    push_at(c, m, pc, c.ebp)?;
    c.ebp = c.esp;
    cmp(c, c.esp, size);
    c.esp = c.esp.wrapping_sub(size);
    Ok(())
}

/// Both list formatters end here, after the shared formatter returns.
fn end_format(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    leave_at(pc, c, m)?;
    ret(c, m, pc + 1, 8)
}

fn leave_at(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eip = pc;
    leave(c, m)
}

fn local(c: &CpuAbi, below: u32) -> u32 {
    c.ebp.wrapping_sub(below)
}

fn format_send_item(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc != 0x2b_7d00 {
        return end_format(0x2b_7d3c, c, m);
    }
    frame(pc, c, m, 0x18)?;
    set_word(c, m, 0x2b_7d06, local(c, 0x18), 0)?;
    logic_flags(c, 0);
    push_at(c, m, 0x2b_7d0b, 3)?;
    push_at(c, m, 0x2b_7d0d, 0)?;
    push_at(c, m, 0x2b_7d0f, c.ecx)?;
    c.ecx = read(c, m, 0x2b_7d10, c.ebp.wrapping_add(8))?;
    c.eax = local(c, 0x18);
    write(c, m, 0x2b_7d16, local(c, 0x14), 0x0c00_02a6)?;
    set_word(c, m, 0x2b_7d1d, local(c, 0x10), 1)?;
    write(c, m, 0x2b_7d23, local(c, 0xc), 0x1300_0601)?;
    set_word(c, m, 0x2b_7d2a, local(c, 8), 2)?;
    write(c, m, 0x2b_7d30, local(c, 4), 0x1400_0602)?;
    call(c, m, 0x2b_7d37, 0x24_c75c, 0x2b_7d3c)
}

fn set_default_text(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    // The string id and the call for it, by the kind at `EDI + 0x208`.
    let text = |c: &mut CpuAbi, m: &mut Guest, id: u32| {
        c.ecx = id;
        c.esi = c.ebp.wrapping_sub(0x200);
        call(c, m, 0x2b_801f, 0x23_0134, 0x2b_8024)
    };
    match pc {
        0x2b_7fc5 => {
            frame(pc, c, m, 0x200)?;
            set_word(c, m, 0x2b_7fce, local(c, 0x200), 0)?;
            logic_flags(c, 0);
            push_at(c, m, 0x2b_7fd6, c.esi)?;
            push_at(c, m, 0x2b_7fd7, c.edi)?;
            c.edi = c.eax;
            c.eax = read(c, m, 0x2b_7fda, c.edi.wrapping_add(0x208))?;
            c.eax = dec(c, c.eax);
            c.edx = c.edi;
            if c.eax == 0 {
                return call(c, m, 0x2b_800f, 0x22_eeee, 0x2b_8014);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                return call(c, m, 0x2b_8003, 0x22_eeee, 0x2b_8008);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                return call(c, m, 0x2b_7ff7, 0x22_eeee, 0x2b_7ffc);
            }
            call(c, m, 0x2b_7feb, 0x22_eeee, 0x2b_7ff0)
        }
        0x2b_7ff0 => text(c, m, 0x1400_02de),
        0x2b_7ffc => text(c, m, 0x1200_02da),
        0x2b_8008 => text(c, m, 0x1100_02dd),
        0x2b_8014 => text(c, m, 0x1300_02dc),
        0x2b_8024 => {
            c.edi = add(c, c.edi, 0x210);
            c.esi = 0x100;
            c.ecx = c.ebp.wrapping_sub(0x200);
            call(c, m, 0x2b_8035, 0x13_fac0, 0x2b_803a)
        }
        0x2b_803a => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2b_803b, c.edi)?;
            call(c, m, 0x2b_803c, 0x22_d2ee, 0x2b_8041)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2b_8041)?;
            c.esi = pop_at(c, m, 0x2b_8042)?;
            leave_at(0x2b_8043, c, m)?;
            ret(c, m, 0x2b_8044, 0)
        }
    }
}

/// `push [ebx + 8]; push [ebx + 4]` after the word at `EBX + 2`.
fn push_request(c: &mut CpuAbi, m: &mut Guest, at: u32, pcs: [u32; 3]) -> Result<(), GuestFault> {
    push_at(c, m, pcs[0], c.ecx)?;
    for (pc, field) in [(pcs[1], 8), (pcs[2], 4)] {
        let value = read(c, m, pc, at.wrapping_add(field))?;
        push_at(c, m, pc, value)?;
    }
    Ok(())
}

fn allocate_send(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_8045 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2b_8046, c.edi)?;
            push_at(c, m, 0x2b_8047, 0xa54)?;
            c.ebx = c.eax;
            return call(c, m, 0x2b_804e, 0x1a_47fd, 0x2b_8053);
        }
        0x2b_8053 => {
            if test(c, c.eax) {
                c.ecx = zero(c);
                c.ecx = word(c, m, 0x2b_8059, c.ebx.wrapping_add(2))?.into();
                c.edi = c.eax;
                push_request(c, m, c.ebx, [0x2b_805f, 0x2b_8060, 0x2b_8063])?;
                return call(c, m, 0x2b_8066, 0x2b_8143, 0x2b_806b);
            }
            c.edi = zero(c);
        }
        0x2b_806b => c.edi = c.eax,
        _ => return finish_allocate(c, m),
    }
    if test(c, c.edi) {
        c.eax = stack(c, m, 0x2b_8075, 0xc)?;
        write(c, m, 0x2b_8079, c.edi.wrapping_add(0x81c), c.eax)?;
        let at = c.esp.wrapping_add(0x10);
        let value = byte(c, m, 0x2b_807f, at)?;
        set_al(c, value);
        set_byte(c, m, 0x2b_8083, c.edi.wrapping_add(0x6c), 1)?;
        set_byte(c, m, 0x2b_8087, c.edi.wrapping_add(0xa30), value)?;
        return call(c, m, 0x2b_808d, 0x14_7f6d, 0x2b_8092);
    }
    finish_allocate(c, m)
}

fn finish_allocate(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = c.edi;
    c.edi = pop_at(c, m, 0x2b_8094)?;
    c.ebx = pop_at(c, m, 0x2b_8095)?;
    ret(c, m, 0x2b_8096, 8)
}

/// The six loaders differ in the two values they pass on.
fn load_send(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    // The loaders are 16 bytes apart.
    let entry = 0x2b_8099 + ((pc - 0x2b_8099) & !0xf);
    let (flag, kind) = match entry {
        0x2b_8099 => (0, 1),
        0x2b_80a9 => (0, 2),
        0x2b_80b9 => (1, 1),
        0x2b_80c9 => (1, 2),
        0x2b_80d9 => (0, 3),
        _ => (0, 4),
    };
    if pc == entry {
        c.eax = stack(c, m, pc, 4)?;
        push_at(c, m, entry + 4, flag)?;
        push_at(c, m, entry + 6, kind)?;
        return call(c, m, entry + 8, 0x2b_8045, entry + 0xd);
    }
    ret(c, m, entry + 0xd, 4)
}

/// The loader for the kind of message at `ECX + 0x81c`, or zero.
fn send_load_function(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = read(c, m, pc, c.ecx.wrapping_add(0x81c))?;
    let mut kind = 0;
    for case in 1..=4 {
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            kind = case;
            break;
        }
    }
    let at = c.ecx.wrapping_add(0xa30);
    let done = match kind {
        1 => {
            let by_name = byte(c, m, 0x2b_812f, at)?;
            cmp8(c, by_name, 0);
            c.eax = if by_name != 0 { 0x2b_80b9 } else { 0x2b_8099 };
            0x2b_8142
        }
        2 => {
            let by_name = byte(c, m, 0x2b_811a, at)?;
            cmp8(c, by_name, 0);
            if by_name != 0 {
                c.eax = 0x2b_80c9;
                0x2b_8128
            } else {
                c.eax = 0x2b_80a9;
                0x2b_812e
            }
        }
        3 => {
            c.eax = 0x2b_80d9;
            0x2b_8119
        }
        4 => {
            c.eax = 0x2b_80e9;
            0x2b_8113
        }
        _ => {
            c.eax = zero(c);
            0x2b_810d
        }
    };
    ret(c, m, done, 0)
}

fn dispose_send(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2b_81a4 => {
            push_at(c, m, pc, c.esi)?;
            c.esi = c.eax;
            c.ecx = c.esi.wrapping_add(0x614);
            call(c, m, 0x2b_81ad, 0x2b_7c86, 0x2b_81b2)
        }
        0x2b_81b2 => call(c, m, pc, 0x14_73d0, 0x2b_81b7),
        _ => {
            c.esi = pop_at(c, m, 0x2b_81b7)?;
            ret(c, m, 0x2b_81b8, 0)
        }
    }
}

fn send_event(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    let busy = byte(c, m, pc, c.ecx.wrapping_add(0xa4c))?;
    set_al(c, busy);
    if test8(c, busy) {
        return ret(c, m, 0x2b_81c8, 4);
    }
    jump(c, 0x2b_81c3, 0x23_00ea)
}

// The message display screen.

fn destroy_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_6a3a => {
            write(c, m, pc, 0x51_ecd4, 0)?;
            logic_flags(c, 0);
            push_at(c, m, 0x2c_6a41, c.esi)?;
            c.esi = c.eax;
            c.eax = c.esi.wrapping_add(0x78c);
            c.ecx = c.eax.wrapping_add(4);
            adjust(c);
            write(c, m, 0x2c_6a53, c.esi, 0x45_cf40)?;
            call(c, m, 0x2c_6a59, 0x22_f092, 0x2c_6a5e)
        }
        0x2c_6a5e => {
            push_at(c, m, pc, 0x14_750b)?;
            push_at(c, m, 0x2c_6a63, 0xe)?;
            push_at(c, m, 0x2c_6a65, 0x80)?;
            c.eax = c.esi.wrapping_add(0x88);
            push_at(c, m, 0x2c_6a70, c.eax)?;
            call(c, m, 0x2c_6a71, 0x03_18d0, 0x2c_6a76)
        }
        0x2c_6a76 => call(c, m, pc, 0x14_74e8, 0x2c_6a7b),
        _ => {
            c.esi = pop_at(c, m, 0x2c_6a7b)?;
            ret(c, m, 0x2c_6a7c, 0)
        }
    }
}

fn construct_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_6aa5 => {
            push_at(c, m, pc, c.edi)?;
            let argument = stack(c, m, 0x2c_6aa6, 8)?;
            push_at(c, m, 0x2c_6aa6, argument)?;
            c.eax = c.esi;
            call(c, m, 0x2c_6aac, 0x24_bb00, 0x2c_6ab1)
        }
        0x2c_6ab1 => {
            push_at(c, m, pc, 0x24_abae)?;
            push_at(c, m, 0x2c_6ab6, 0xe)?;
            push_at(c, m, 0x2c_6ab8, 0x80)?;
            c.eax = c.esi.wrapping_add(0x88);
            push_at(c, m, 0x2c_6ac3, c.eax)?;
            write(c, m, 0x2c_6ac4, c.esi, 0x45_cf40)?;
            call(c, m, 0x2c_6aca, 0x02_0670, 0x2c_6acf)
        }
        0x2c_6acf => {
            c.eax = zero(c);
            write(c, m, 0x2c_6ad1, c.esi.wrapping_add(0x788), c.eax)?;
            push_at(c, m, 0x2c_6ad7, 4)?;
            c.edi = c.esi.wrapping_add(0x78c);
            push_at(c, m, 0x2c_6adf, 0x45_d008)?;
            for (at, field) in [(0x2c_6ae4, 8), (0x2c_6ae7, 4), (0x2c_6aea, 0xc)] {
                write(c, m, at, c.edi.wrapping_add(field), c.eax)?;
            }
            push_at(c, m, 0x2c_6aed, 0xe)?;
            c.eax = pop_at(c, m, 0x2c_6aef)?;
            write(c, m, 0x2c_6af0, c.edi, 0x45_bdb0)?;
            write(c, m, 0x2c_6af6, c.edi.wrapping_add(0x10), c.esi)?;
            write(c, m, 0x2c_6af9, c.edi.wrapping_add(0x14), 0x2c_6ecf)?;
            call(c, m, 0x2c_6b00, 0x1a_480d, 0x2c_6b05)
        }
        0x2c_6b05 => {
            write(c, m, pc, c.esi.wrapping_add(0x70), c.eax)?;
            call(c, m, 0x2c_6b08, 0x16_b790, 0x2c_6b0d)
        }
        0x2c_6b0d => {
            c.ecx = c.esi.wrapping_add(0x84);
            c.edx = c.edi;
            call(c, m, 0x2c_6b15, 0x22_f4cd, 0x2c_6b1a)
        }
        _ => {
            c.eax = c.esi;
            c.edi = pop_at(c, m, 0x2c_6b1c)?;
            ret(c, m, 0x2c_6b1d, 4)
        }
    }
}

fn display_event(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_6b20 => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2c_6b21, c.edi)?;
            c.edx = c.ecx;
            return call(c, m, 0x2c_6b24, 0x22_eeee, 0x2c_6b29);
        }
        0x2c_6b29 => {
            c.ecx = stack(c, m, pc, 0xc)?;
            let kind = read(c, m, 0x2c_6b2d, c.ecx)?;
            cmp(c, kind, 5);
            c.edi = c.eax;
            if kind == 5 {
                c.esi = read(c, m, 0x2c_6b34, c.ecx.wrapping_add(8))?;
                c.esi = dec(c, c.esi);
                let second = if c.esi == 0 {
                    true
                } else {
                    c.esi = dec(c, c.esi);
                    if c.esi == 0 {
                        c.eax = c.esp.wrapping_add(0xc);
                        return call(c, m, 0x2c_6b41, 0x2c_6fbc, 0x2c_6b46);
                    }
                    false
                };
                if second && test(c, c.edi) {
                    set_al(c, 1);
                    set_byte(c, m, 0x2c_6b50, c.edi.wrapping_add(0x7ecc), 1)?;
                    return finish_event(c, m);
                }
            }
            push_at(c, m, 0x2c_6b58, c.ecx)?;
            c.ecx = c.edx;
            return call(c, m, 0x2c_6b5b, 0x24_c024, 0x2c_6b60);
        }
        0x2c_6b46 => set_al(c, 1),
        _ => {}
    }
    finish_event(c, m)
}

fn finish_event(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop_at(c, m, 0x2c_6b60)?;
    c.esi = pop_at(c, m, 0x2c_6b61)?;
    ret(c, m, 0x2c_6b62, 4)
}

/// The reply list's rows: a string id and the row's value.
const REPLIES: [(u32, u16); 14] = [
    (0x1500_02b5, 1),
    (0x1600_02b6, 2),
    (0x2000_02b7, 3),
    (0x1300_02bb, 4),
    (0x1400_02bc, 5),
    (0x1e00_02bd, 6),
    (0x1200_02b0, 7),
    (0x1300_02b1, 8),
    (0x1300_02b2, 9),
    (0x1400_02b3, 10),
    (0x0c00_02e4, 12),
    (0x0e00_02e5, 13),
    (0x0d00_02ac, 11),
    (0x1000_02ad, 0),
];

fn format_reply_item(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc != 0x2c_6dd8 {
        return end_format(0x2c_6ea3, c, m);
    }
    frame(pc, c, m, 0x70)?;
    set_word(c, m, 0x2c_6dde, local(c, 0x70), 0)?;
    logic_flags(c, 0);
    push_at(c, m, 0x2c_6de3, 0xe)?;
    push_at(c, m, 0x2c_6de5, 0)?;
    push_at(c, m, 0x2c_6de7, c.ecx)?;
    c.ecx = read(c, m, 0x2c_6de8, c.ebp.wrapping_add(8))?;
    c.eax = local(c, 0x70);
    // The id stores are 7 bytes and the value stores 6.
    let mut at = 0x2c_6dee;
    let mut below = 0x6c;
    for (id, value) in REPLIES {
        write(c, m, at, local(c, below), id)?;
        at += 7;
        if value != 0 {
            set_word(c, m, at, local(c, below - 4), value)?;
            at += 6;
        }
        below = below.wrapping_sub(8);
    }
    call(c, m, 0x2c_6e9e, 0x24_c75c, 0x2c_6ea3)
}

fn play_attachment(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc == 0x2c_6fbc {
        push_at(c, m, pc, c.esi)?;
        c.esi = read(c, m, 0x2c_6fbd, c.eax)?;
        return call(c, m, 0x2c_6fbf, 0x22_eeee, 0x2c_6fc4);
    }
    c.ecx = c.eax;
    c.eax = read(c, m, 0x2c_6fc6, c.esi.wrapping_add(4))?;
    c.esi = pop_at(c, m, 0x2c_6fc9)?;
    jump(c, 0x2c_6fca, 0x2c_7a6a)
}

fn advance_message(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_7215 => {
            push_at(c, m, pc, c.esi)?;
            call(c, m, 0x2c_7216, 0x22_eeee, 0x2c_721b)
        }
        0x2c_721b => {
            c.esi = c.eax;
            call(c, m, 0x2c_721d, 0x2c_788a, 0x2c_7222)
        }
        _ => {
            c.esi = pop_at(c, m, 0x2c_7222)?;
            ret(c, m, 0x2c_7223, 0)
        }
    }
}

/// Whether the first message sorts before the second: unread first, then by
/// its 64-bit time.
fn compare_messages(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edx = stack(c, m, pc, 8)?;
    c.ecx = read(c, m, 0x2c_72f4, c.edx.wrapping_add(0x1c))?;
    push_at(c, m, 0x2c_72f7, c.ebx)?;
    c.ecx = shr(c, c.ecx, 0xb);
    logic_flags(c, 0);
    set_al(c, 0);
    c.ecx = c.ecx & !0xff | c.ecx & 1;
    let second = test8(c, c.ecx as u8);
    push_at(c, m, 0x2c_7300, c.esi)?;
    c.esi = stack(c, m, 0x2c_7301, 0xc)?;
    'done: {
        if second {
            c.ebx = read(c, m, 0x2c_7307, c.esi.wrapping_add(0x1c))?;
            c.ebx = shr(c, c.ebx, 0xb);
            if !test8(c, c.ebx as u8 & 1) {
                inc_flags(c, 0);
                set_al(c, 1);
                break 'done;
            }
        }
        c.ebx = read(c, m, 0x2c_7316, c.esi.wrapping_add(0x1c))?;
        c.ebx = shr(c, c.ebx, 0xb);
        if test8(c, c.ebx as u8 & 1) && !test8(c, c.ecx as u8) {
            logic_flags(c, 0);
            set_al(c, 0);
            break 'done;
        }
        c.ecx = read(c, m, 0x2c_7329, c.esi.wrapping_add(0x34))?;
        push_at(c, m, 0x2c_732c, c.edi)?;
        c.edi = read(c, m, 0x2c_732d, c.edx.wrapping_add(0x34))?;
        cmp(c, c.ecx, c.edi);
        let earlier = if c.ecx < c.edi {
            true
        } else if c.ecx != c.edi {
            false
        } else {
            c.ecx = read(c, m, 0x2c_7336, c.esi.wrapping_add(0x30))?;
            let other = read(c, m, 0x2c_7339, c.edx.wrapping_add(0x30))?;
            cmp(c, c.ecx, other);
            c.ecx < other
        };
        if earlier {
            set_al(c, 1);
        }
        c.edi = pop_at(c, m, 0x2c_7340)?;
    }
    c.esi = pop_at(c, m, 0x2c_7341)?;
    c.ebx = pop_at(c, m, 0x2c_7342)?;
    ret(c, m, 0x2c_7343, 0xc)
}

fn play_voice(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_7a6a => {
            push_at(c, m, pc, c.esi)?;
            push_at(c, m, 0x2c_7a6b, c.edi)?;
            c.esi = c.eax;
            c.edi = c.ecx;
            call(c, m, 0x2c_7a70, 0x05_3940, 0x2c_7a75)
        }
        0x2c_7a75 => {
            c.eax = read(c, m, pc, c.edi.wrapping_add(0x7eb0))?;
            if test(c, c.eax) {
                push_at(c, m, 0x2c_7a7f, c.eax)?;
                c.edi = add(c, c.edi, 0x3514);
                push_at(c, m, 0x2c_7a86, c.edi)?;
                c.eax = c.esi;
                return call(c, m, 0x2c_7a89, 0x05_38e0, 0x2c_7a8e);
            }
            push_at(c, m, 0x2c_7a91, 2)?;
            c.eax = pop_at(c, m, 0x2c_7a93)?;
            c.edi = pop_at(c, m, 0x2c_7a94)?;
            c.esi = pop_at(c, m, 0x2c_7a95)?;
            jump(c, 0x2c_7a96, 0x23_6299)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2c_7a8e)?;
            c.esi = pop_at(c, m, 0x2c_7a8f)?;
            ret(c, m, 0x2c_7a90, 0)
        }
    }
}

// The voice message recorder.

fn construct_record_button(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc == 0x2c_8f36 {
        let value = stack(c, m, pc, 8)?;
        push_at(c, m, pc, value)?;
        c.eax = c.esi;
        let value = stack(c, m, 0x2c_8f3c, 8)?;
        push_at(c, m, 0x2c_8f3c, value)?;
        return call(c, m, 0x2c_8f40, 0x25_3c8b, 0x2c_8f45);
    }
    write(c, m, 0x2c_8f45, c.esi, 0x45_d5d0)?;
    c.eax = c.esi;
    ret(c, m, 0x2c_8f4d, 8)
}

/// One direction of the focus walk; the two bodies share a layout.
struct Focus {
    base: u32,
    /// The sibling link the walk follows.
    forward: u32,
    /// The link back to the other end.
    back: u32,
}

fn focus_next(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    let f = Focus {
        base: 0x2c_8f56,
        forward: 0x18,
        back: 0x1c,
    };
    focus(pc, c, m, f)
}

fn focus_previous(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    let f = Focus {
        base: 0x2c_8fb4,
        forward: 0x1c,
        back: 0x18,
    };
    focus(pc, c, m, f)
}

fn focus(pc: u32, c: &mut CpuAbi, m: &mut Guest, f: Focus) -> Out {
    let base = f.base;
    let offset = pc - base;
    if offset == 0 {
        c.eax = read(c, m, pc, c.ecx.wrapping_add(f.forward))?;
        if !test(c, c.eax) {
            c.edx = read(c, m, base + 7, c.ecx.wrapping_add(f.back))?;
            c.eax = c.ecx;
            rewind(c, m, base + 0x10, f.back)?;
        }
        push_at(c, m, base + 0x17, c.esi)?;
        return walk(c, m, base);
    }
    if offset == 0x21 {
        let visible = c.eax as u8;
        if test8(c, visible) {
            let shown = byte(c, m, base + 0x25, c.esi.wrapping_add(0x6e))?;
            cmp8(c, shown, 0);
            if shown != 0 {
                push_at(c, m, base + 0x4a, 0)?;
                c.eax = c.ecx;
                return call(c, m, base + 0x4e, 0x22_ecb4, base + 0x53);
            }
        }
        c.eax = read(c, m, base + 0x2b, c.esi.wrapping_add(f.forward))?;
        if !test(c, c.eax) {
            c.edx = read(c, m, base + 0x32, c.esi.wrapping_add(f.back))?;
            c.eax = c.esi;
            rewind(c, m, base + 0x3b, f.back)?;
        }
        return walk(c, m, base);
    }
    if offset == 0x53 {
        push_at(c, m, base + 0x53, 1)?;
        c.eax = c.esi;
        return call(c, m, base + 0x57, 0x22_ecb4, base + 0x5c);
    }
    c.esi = pop_at(c, m, base + 0x5c)?;
    ret(c, m, base + 0x5d, 0)
}

/// Follow `back` from `EDX` to the far end.
fn rewind(c: &mut CpuAbi, m: &mut Guest, pc: u32, back: u32) -> Result<(), GuestFault> {
    while test(c, c.edx) {
        c.eax = c.edx;
        c.edx = read(c, m, pc, c.eax.wrapping_add(back))?;
    }
    Ok(())
}

/// Take `EAX` as the next candidate and ask whether it can hold focus.
fn walk(c: &mut CpuAbi, m: &mut Guest, base: u32) -> Out {
    c.esi = c.eax;
    if test(c, c.esi) {
        c.eax = c.esi;
        return call(c, m, base + 0x1c, 0x22_e37f, base + 0x21);
    }
    c.esi = pop_at(c, m, base + 0x48)?;
    ret(c, m, base + 0x49, 0)
}

fn load_record(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9012 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2c_9013, c.esi)?;
            push_at(c, m, 0x2c_9014, c.edi)?;
            push_at(c, m, 0x2c_9015, 0xbac)?;
            call(c, m, 0x2c_901a, 0x1a_47fd, 0x2c_901f)
        }
        0x2c_901f => {
            test(c, c.eax);
            c.esi = stack(c, m, 0x2c_9021, 0x10)?;
            if c.eax != 0 {
                c.ecx = zero(c);
                c.ecx = word(c, m, 0x2c_9029, c.esi.wrapping_add(2))?.into();
                c.ebx = c.eax;
                push_request(c, m, c.esi, [0x2c_902f, 0x2c_9030, 0x2c_9033])?;
                return call(c, m, 0x2c_9036, 0x2c_9054, 0x2c_903b);
            }
            c.edi = zero(c);
            show_record(c, m)
        }
        0x2c_903b => {
            c.edi = c.eax;
            show_record(c, m)
        }
        _ => {
            c.eax = c.edi;
            c.edi = pop_at(c, m, 0x2c_904e)?;
            c.esi = pop_at(c, m, 0x2c_904f)?;
            c.ebx = pop_at(c, m, 0x2c_9050)?;
            ret(c, m, 0x2c_9051, 4)
        }
    }
}

fn show_record(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = c.esi;
    set_byte(c, m, 0x2c_9043, c.edi.wrapping_add(0x6c), 1)?;
    call(c, m, 0x2c_9047, 0x14_7f6d, 0x2c_904c)
}

fn dispose_record(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_93a7 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2c_93a8, c.esi)?;
            c.ebx = c.ecx;
            push_at(c, m, 0x2c_93ab, c.edi)?;
            c.eax = c.ebx;
            call(c, m, 0x2c_93ae, 0x1a_2c81, 0x2c_93b3)
        }
        0x2c_93b3 => {
            c.esi = read(c, m, pc, c.ebx.wrapping_add(0x62c))?;
            c.edi = c.eax;
            call(c, m, 0x2c_93bb, 0x05_37b0, 0x2c_93c0)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2c_93c0)?;
            c.esi = pop_at(c, m, 0x2c_93c1)?;
            c.ecx = c.ebx;
            c.ebx = pop_at(c, m, 0x2c_93c4)?;
            jump(c, 0x2c_93c5, 0x22_e335)
        }
    }
}

fn update_record(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    let button = |c: &mut CpuAbi, m: &mut Guest| call(c, m, 0x2c_9425, 0x2c_9438, 0x2c_942a);
    match pc {
        0x2c_93ca => {
            push_at(c, m, pc, c.esi)?;
            c.esi = c.ecx;
            push_at(c, m, 0x2c_93cd, c.edi)?;
            c.edi = read(c, m, 0x2c_93ce, c.esi.wrapping_add(0x610))?;
            cmp(c, c.edi, 3);
            if c.edi == 3 {
                c.eax = c.esi;
                return call(c, m, 0x2c_93db, 0x1a_2c81, 0x2c_93e0);
            }
        }
        0x2c_93e0 => {
            push_at(c, m, pc, c.eax)?;
            return call(c, m, 0x2c_93e1, 0x05_3970, 0x2c_93e6);
        }
        0x2c_93e6 => {
            let busy = c.eax as u8;
            if !test8(c, busy) {
                return stop_update(c, m);
            }
        }
        0x2c_93f6 => {
            push_at(c, m, pc, c.eax)?;
            return call(c, m, 0x2c_93f7, 0x05_3970, 0x2c_93fc);
        }
        0x2c_93fc => {
            let busy = c.eax as u8;
            if test8(c, busy) {
                return button(c, m);
            }
            // The playback ended on its own: drop the peaks too.
            c.edi = c.esi.wrapping_add(0xba8);
            c.eax = zero(c);
            write(c, m, 0x2c_9408, c.edi, c.eax)?;
            c.edi = c.edi.wrapping_add(if c.eflags & 0x400 == 0 {
                4
            } else {
                4_u32.wrapping_neg()
            });
            return stop_update(c, m);
        }
        0x2c_9425 => return button(c, m),
        0x2c_942a => return call(c, m, pc, 0x2c_9482, 0x2c_942f),
        _ => {
            c.edi = pop_at(c, m, 0x2c_942f)?;
            c.ecx = c.esi;
            c.esi = pop_at(c, m, 0x2c_9432)?;
            return jump(c, 0x2c_9433, 0x22_e391);
        }
    }
    // 0x2c93ea
    cmp(c, c.edi, 1);
    if c.edi == 1 {
        c.eax = c.esi;
        return call(c, m, 0x2c_93f1, 0x1a_2c81, 0x2c_93f6);
    }
    button(c, m)
}

/// `0x2c9409`: the recording or playback is over.
fn stop_update(c: &mut CpuAbi, m: &mut Guest) -> Out {
    write(c, m, 0x2c_9409, c.esi.wrapping_add(0x610), 2)?;
    c.eax = read(c, m, 0x2c_9413, 0x54_d5b8)?;
    c.edi = c.esi;
    write(c, m, 0x2c_941a, c.esi.wrapping_add(0x618), c.eax)?;
    call(c, m, 0x2c_9420, 0x2c_974c, 0x2c_9425)
}

fn update_button_key(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9438 => {
            push_at(c, m, pc, 0)?;
            push_at(c, m, 0x2c_943a, 1)?;
            push_at(c, m, 0x2c_943c, 6)?;
            c.ecx = c.esi;
            call(c, m, 0x2c_9440, 0x22_edb8, 0x2c_9445)
        }
        0x2c_9445 => {
            if !test(c, c.eax) {
                return ret(c, m, 0x2c_9481, 0);
            }
            c.ecx = read(c, m, 0x2c_9449, c.esi.wrapping_add(0x610))?;
            cmp(c, c.ecx, 0);
            let id = if c.ecx == 0 {
                0x1300_0603
            } else {
                c.ecx = dec(c, c.ecx);
                if c.ecx == 0 {
                    0x1900_0604
                } else {
                    c.ecx = dec(c, c.ecx);
                    if c.ecx == 0 {
                        0x1600_0605
                    } else {
                        c.ecx = dec(c, c.ecx);
                        if c.ecx != 0 {
                            return ret(c, m, 0x2c_9481, 0);
                        }
                        0x1800_0606
                    }
                }
            };
            c.ecx = id;
            push_at(c, m, 0x2c_9477, c.edi)?;
            push_at(c, m, 0x2c_9478, c.ecx)?;
            c.edi = c.eax;
            call(c, m, 0x2c_947b, 0x25_3b1a, 0x2c_9480)
        }
        _ => {
            c.edi = pop_at(c, m, 0x2c_9480)?;
            ret(c, m, 0x2c_9481, 0)
        }
    }
}

fn record_event(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9501 => {
            push_at(c, m, pc, c.esi)?;
            c.esi = stack(c, m, 0x2c_9502, 8)?;
            let kind = read(c, m, 0x2c_9506, c.esi)?;
            cmp(c, kind, 5);
            push_at(c, m, 0x2c_9509, c.edi)?;
            c.edi = c.ecx;
            if kind == 5 {
                c.eax = read(c, m, 0x2c_950e, c.esi.wrapping_add(8))?;
                c.eax = dec(c, c.eax);
                let cancel = c.eax == 0 || {
                    cmp(c, c.eax, 0xc);
                    c.eax = c.eax.wrapping_sub(0xc);
                    c.eax == 0
                };
                if cancel {
                    push_at(c, m, 0x2c_9519, c.esi)?;
                    c.eax = c.edi;
                    return call(c, m, 0x2c_951c, 0x2c_9731, 0x2c_9521);
                }
            }
        }
        0x2c_9521 => {
            let handled = c.eax as u8;
            if test8(c, handled) {
                return finish_record_event(c, m);
            }
        }
        _ => return finish_record_event(c, m),
    }
    push_at(c, m, 0x2c_9525, c.esi)?;
    c.ecx = c.edi;
    call(c, m, 0x2c_9528, 0x23_00ea, 0x2c_952d)
}

fn finish_record_event(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.edi = pop_at(c, m, 0x2c_952d)?;
    c.esi = pop_at(c, m, 0x2c_952e)?;
    ret(c, m, 0x2c_952f, 4)
}

fn recording_stop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9609 => {
            c.eax = read(c, m, pc, c.eax.wrapping_add(4))?;
            push_at(c, m, 0x2c_960c, c.edi)?;
            c.edi = c.ecx;
            call(c, m, 0x2c_960f, 0x2c_95ac, 0x2c_9614)
        }
        0x2c_9614 => call(c, m, pc, 0x2c_974c, 0x2c_9619),
        _ => {
            set_al(c, 1);
            c.edi = pop_at(c, m, 0x2c_961b)?;
            ret(c, m, 0x2c_961c, 0)
        }
    }
}

fn playback_end(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9677 => {
            push_at(c, m, pc, c.ebx)?;
            push_at(c, m, 0x2c_9678, c.edi)?;
            c.edi = c.ecx;
            c.ebx = c.edi.wrapping_add(0x610);
            let state = read(c, m, 0x2c_9681, c.ebx)?;
            cmp(c, state, 3);
            if state == 3 {
                push_at(c, m, 0x2c_9686, c.esi)?;
                c.esi = read(c, m, 0x2c_9687, c.eax.wrapping_add(4))?;
                return call(c, m, 0x2c_968a, 0x05_3940, 0x2c_968f);
            }
        }
        0x2c_968f => {
            write(c, m, pc, c.ebx, 2)?;
            c.eax = read(c, m, 0x2c_9695, 0x54_d5b8)?;
            write(c, m, 0x2c_969a, c.edi.wrapping_add(0x618), c.eax)?;
            c.esi = pop_at(c, m, 0x2c_96a0)?;
            return call(c, m, 0x2c_96a1, 0x2c_974c, 0x2c_96a6);
        }
        _ => {
            c.edi = pop_at(c, m, 0x2c_96a6)?;
            set_al(c, 1);
            c.ebx = pop_at(c, m, 0x2c_96a9)?;
            return ret(c, m, 0x2c_96aa, 0);
        }
    }
    call(c, m, 0x2c_96a1, 0x2c_974c, 0x2c_96a6)
}

fn recording_reset(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_96ab => {
            c.eax = read(c, m, pc, c.esi.wrapping_add(0x610))?;
            cmp(c, c.eax, 3);
            if c.eax == 3 {
                c.eax = stack(c, m, 0x2c_96b6, 4)?;
                c.ecx = c.esi;
                return call(c, m, 0x2c_96bc, 0x2c_9677, 0x2c_96c1);
            }
            cmp(c, c.eax, 1);
            if c.eax == 1 {
                c.eax = stack(c, m, 0x2c_96c8, 4)?;
                c.ecx = c.esi;
                return call(c, m, 0x2c_96ce, 0x2c_9609, 0x2c_96d3);
            }
            clear_recording(c, m)
        }
        0x2c_96c1 | 0x2c_96d3 => clear_recording(c, m),
        _ => {
            set_al(c, 1);
            c.edi = pop_at(c, m, 0x2c_972d)?;
            ret(c, m, 0x2c_972e, 4)
        }
    }
}

/// `0x2c96d3`: back to idle, with the peaks and the sample buffer cleared.
fn clear_recording(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.eax = read(c, m, 0x2c_96d3, c.esi.wrapping_add(0x624))?;
    c.edx = zero(c);
    cmp(c, c.eax, c.edx);
    for (pc, field) in [(0x2c_96dd, 0x610), (0x2c_96e3, 0x614), (0x2c_96e9, 0x618)] {
        write(c, m, pc, c.esi.wrapping_add(field), c.edx)?;
    }
    if c.eax != c.edx {
        write(c, m, 0x2c_96f1, c.eax, c.edx)?;
    }
    c.eax = read(c, m, 0x2c_96f3, c.esi.wrapping_add(0x628))?;
    cmp(c, c.eax, c.edx);
    if c.eax != c.edx {
        write(c, m, 0x2c_96fd, c.eax, c.edx)?;
    }
    push_at(c, m, 0x2c_96ff, c.edi)?;
    c.edi = read(c, m, 0x2c_9700, c.esi.wrapping_add(0x61c))?;
    cmp(c, c.edi, c.edx);
    if c.edi != c.edx {
        c.ecx = read(c, m, 0x2c_970a, c.esi.wrapping_add(0x620))?;
        cmp(c, c.ecx, c.edx);
        if c.ecx > c.edx {
            let step = |c: &CpuAbi, size: u32| {
                if c.eflags & 0x400 == 0 {
                    size
                } else {
                    size.wrapping_neg()
                }
            };
            c.edx = c.ecx;
            c.ecx = shr(c, c.ecx, 2);
            c.eax = zero(c);
            while c.ecx != 0 {
                write(c, m, 0x2c_971b, c.edi, c.eax)?;
                c.edi = c.edi.wrapping_add(step(c, 4));
                c.ecx -= 1;
            }
            c.ecx = c.edx & 3;
            logic_flags(c, c.ecx);
            while c.ecx != 0 {
                set_byte(c, m, 0x2c_9722, c.edi, c.eax as u8)?;
                c.edi = c.edi.wrapping_add(step(c, 1));
                c.ecx -= 1;
            }
        }
    }
    c.edi = c.esi;
    call(c, m, 0x2c_9726, 0x2c_974c, 0x2c_972b)
}

fn recording_cancel(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_9731 => {
            push_at(c, m, pc, c.esi)?;
            let argument = stack(c, m, 0x2c_9732, 8)?;
            push_at(c, m, 0x2c_9732, argument)?;
            c.esi = c.eax;
            call(c, m, 0x2c_9738, 0x2c_96ab, 0x2c_973d)
        }
        0x2c_973d => {
            push_at(c, m, pc, 3)?;
            c.ecx = c.esi;
            call(c, m, 0x2c_9741, 0x22_e957, 0x2c_9746)
        }
        _ => {
            set_al(c, 1);
            c.esi = pop_at(c, m, 0x2c_9748)?;
            ret(c, m, 0x2c_9749, 4)
        }
    }
}

/// Show, hide and focus the recorder's buttons for the state at `EDI + 0x610`.
fn display_recording_mode(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    let bl = |c: &CpuAbi| c.ebx as u8;
    let at = |c: &CpuAbi, offset: u32| c.edi.wrapping_add(offset);
    match pc {
        0x2c_974c => {
            c.eax = read(c, m, pc, at(c, 0x610))?;
            push_at(c, m, 0x2c_9752, c.ebx)?;
            c.ebx = zero(c);
            cmp(c, c.eax, c.ebx);
            push_at(c, m, 0x2c_9757, c.esi)?;
            let mut state = 0;
            if c.eax != 0 {
                c.eax = dec(c, c.eax);
                if c.eax == 0 {
                    state = 1;
                } else {
                    c.eax = dec(c, c.eax);
                    if c.eax == 0 {
                        state = 2;
                    } else {
                        c.eax = dec(c, c.eax);
                        if c.eax != 0 {
                            return leave_display(c, m);
                        }
                        state = 3;
                    }
                }
            }
            match state {
                1 => {
                    c.esi = at(c, 0x630);
                    set_byte(c, m, 0x2c_97c5, at(c, 0x69e), bl(c))?;
                    call(c, m, 0x2c_97cb, 0x22_ed7a, 0x2c_97d0)
                }
                3 => {
                    push_at(c, m, 0x2c_976f, c.ebp)?;
                    c.ebp = at(c, 0x69e);
                    c.esi = at(c, 0x730);
                    set_byte(c, m, 0x2c_977c, c.ebp, 1)?;
                    set_byte(c, m, 0x2c_9780, at(c, 0x79e), bl(c))?;
                    call(c, m, 0x2c_9786, 0x22_ed7a, 0x2c_978b)
                }
                _ => {
                    c.esi = at(c, 0x730);
                    set_byte(c, m, 0x2c_97f0, at(c, 0x69e), 1)?;
                    set_byte(c, m, 0x2c_97f7, at(c, 0x79e), bl(c))?;
                    call(c, m, 0x2c_97fd, 0x22_ed7a, 0x2c_9802)
                }
            }
        }
        0x2c_978b => {
            let shown = c.eax as u8;
            if test8(c, shown) {
                set_byte(c, m, 0x2c_978f, c.ebp, 1)?;
            }
            c.esi = at(c, 0x830);
            set_byte(c, m, 0x2c_9799, at(c, 0x89e), bl(c))?;
            call(c, m, 0x2c_979f, 0x22_ed7a, 0x2c_97a4)
        }
        0x2c_97a4 => {
            let shown = c.eax as u8;
            test8(c, shown);
            c.ebp = pop_at(c, m, 0x2c_97a6)?;
            if shown != 0 {
                push_at(c, m, 0x2c_97a9, 1)?;
                c.eax = at(c, 0x930);
                return call(c, m, 0x2c_97b1, 0x22_ecb4, 0x2c_97b6);
            }
            set_byte(c, m, 0x2c_97b6, at(c, 0x99e), 1)?;
            leave_display(c, m)
        }
        0x2c_97b6 => {
            set_byte(c, m, pc, at(c, 0x99e), 1)?;
            leave_display(c, m)
        }
        0x2c_97d0 => {
            let shown = c.eax as u8;
            if test8(c, shown) {
                push_at(c, m, 0x2c_97d4, 1)?;
                c.eax = at(c, 0x730);
                return call(c, m, 0x2c_97dc, 0x22_ecb4, 0x2c_97e1);
            }
            set_byte(c, m, 0x2c_97e1, at(c, 0x79e), 1)?;
            last_button(c, m)
        }
        0x2c_97e1 => {
            set_byte(c, m, pc, at(c, 0x79e), 1)?;
            last_button(c, m)
        }
        0x2c_9802 => {
            let shown = c.eax as u8;
            if test8(c, shown) {
                push_at(c, m, 0x2c_9806, 1)?;
                c.eax = at(c, 0x630);
                return call(c, m, 0x2c_980e, 0x22_ecb4, 0x2c_9813);
            }
            last_button(c, m)
        }
        0x2c_9813 => last_button(c, m),
        0x2c_982b => {
            let shown = c.eax as u8;
            if test8(c, shown) {
                c.eax = at(c, 0x830);
                push_at(c, m, 0x2c_9835, 1)?;
                return call(c, m, 0x2c_9837, 0x22_ecb4, 0x2c_983c);
            }
            leave_display(c, m)
        }
        _ => leave_display(c, m),
    }
}

/// `0x2c9813`: the fourth button, common to the states but recording.
fn last_button(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = c.edi.wrapping_add(0x930);
    set_byte(c, m, 0x2c_9819, c.edi.wrapping_add(0x99e), c.ebx as u8)?;
    set_byte(c, m, 0x2c_981f, c.edi.wrapping_add(0x89e), 1)?;
    call(c, m, 0x2c_9826, 0x22_ed7a, 0x2c_982b)
}

fn leave_display(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.esi = pop_at(c, m, 0x2c_983c)?;
    c.ebx = pop_at(c, m, 0x2c_983d)?;
    ret(c, m, 0x2c_983e, 0)
}

fn record_pressed(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    match pc {
        0x2c_983f => {
            push_at(c, m, pc, c.ebx)?;
            c.ebx = c.ecx;
            c.eax = read(c, m, 0x2c_9842, c.ebx.wrapping_add(0x610))?;
            cmp(c, c.eax, 0);
            push_at(c, m, 0x2c_984b, c.esi)?;
            if c.eax == 0 {
                c.eax = stack(c, m, 0x2c_987d, 0xc)?;
                c.esi = read(c, m, 0x2c_9881, c.eax)?;
                c.eax = c.ebx;
                return call(c, m, 0x2c_9885, 0x2c_9532, 0x2c_988a);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                c.eax = stack(c, m, 0x2c_986e, 0xc)?;
                c.eax = read(c, m, 0x2c_9872, c.eax)?;
                c.ecx = c.ebx;
                return call(c, m, 0x2c_9876, 0x2c_9609, 0x2c_987b);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                push_at(c, m, 0x2c_9854, c.edi)?;
                c.edi = stack(c, m, 0x2c_9855, 0x10)?;
                let argument = read(c, m, 0x2c_9859, c.edi)?;
                push_at(c, m, 0x2c_9859, argument)?;
                c.esi = c.ebx;
                return call(c, m, 0x2c_985d, 0x2c_96ab, 0x2c_9862);
            }
        }
        0x2c_9862 => {
            c.esi = read(c, m, pc, c.edi)?;
            c.eax = c.ebx;
            return call(c, m, 0x2c_9866, 0x2c_9532, 0x2c_986b);
        }
        0x2c_986b => c.edi = pop_at(c, m, pc)?,
        _ => {}
    }
    c.esi = pop_at(c, m, 0x2c_988a)?;
    c.ebx = pop_at(c, m, 0x2c_988b)?;
    ret(c, m, 0x2c_988c, 8)
}

fn play_pressed(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc == 0x2c_98b7 {
        c.eax = read(c, m, pc, c.ecx.wrapping_add(0x610))?;
        c.eax = dec(c, c.eax);
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            c.eax = stack(c, m, 0x2c_98d1, 4)?;
            let argument = read(c, m, 0x2c_98d5, c.eax)?;
            push_at(c, m, 0x2c_98d5, argument)?;
            c.eax = c.ecx;
            return call(c, m, 0x2c_98d9, 0x2c_961d, 0x2c_98de);
        }
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            c.eax = stack(c, m, 0x2c_98c4, 4)?;
            c.eax = read(c, m, 0x2c_98c8, c.eax)?;
            return call(c, m, 0x2c_98ca, 0x2c_9677, 0x2c_98cf);
        }
    }
    ret(c, m, 0x2c_98de, 8)
}

fn done_pressed(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Out {
    if pc == 0x2c_98e1 {
        c.eax = read(c, m, pc, c.ecx.wrapping_add(0x610))?;
        cmp(c, c.eax, 0);
        if c.eax == 0 {
            c.eax = stack(c, m, 0x2c_9918, 4)?;
            let argument = read(c, m, 0x2c_991c, c.eax)?;
            push_at(c, m, 0x2c_991c, argument)?;
            c.eax = c.ecx;
            return call(c, m, 0x2c_9920, 0x2c_9731, 0x2c_9925);
        }
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            c.eax = stack(c, m, 0x2c_990b, 4)?;
            c.eax = read(c, m, 0x2c_990f, c.eax)?;
            return call(c, m, 0x2c_9911, 0x2c_9609, 0x2c_9916);
        }
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            push_at(c, m, 0x2c_9902, 3)?;
            return call(c, m, 0x2c_9904, 0x22_e957, 0x2c_9909);
        }
        c.eax = dec(c, c.eax);
        if c.eax == 0 {
            c.eax = stack(c, m, 0x2c_98f5, 4)?;
            c.eax = read(c, m, 0x2c_98f9, c.eax)?;
            return call(c, m, 0x2c_98fb, 0x2c_9677, 0x2c_9900);
        }
    }
    ret(c, m, 0x2c_9925, 8)
}
