//! `BSP_SWITCH` `0x0011c1b0`: switch the structure BSP. The body replays
//! retail exactly, register and stack effect for effect, and makes its
//! guest calls (the listener table's callbacks and the five direct
//! callouts) as call transfers resumed at the retail site after each
//! (`docs/apps/studio/realtime-edits.md`, "Collision"; the point's contract in
//! `guest_layout::points::BSP_SWITCH`).
//!
//! The port pushes each call's arguments and the resume PC, as the
//! original's `push`/`call` does, and returns a `TransferAbi::call`; the
//! runner turns the pushed PC into a continuation. The callee's own
//! return cleanup moves ESP exactly as the original's did, so each resume
//! segment starts in the guest's post-call state.
use crate::glue::{Memory, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault, TransferAbi};

/// The game globals pointer; its `+2` word is the loaded BSP index.
const GAME_GLOBALS: u32 = 0x004e_6948;
/// The active structure BSP index (`i16`, `-1` for none).
const ACTIVE_BSP: u32 = 0x0046_86c4;
/// The scenario's structure record block: `+0x210` count, `+0x214` records.
const STRUCTURE: u32 = 0x004e_0350;
const RECORDS_COUNT: u32 = 0x210;
const RECORDS: u32 = 0x214;
/// One structure record.
const RECORD_STRIDE: u32 = 0x44;
const RECORD_BSP: u32 = 0x14;
const RECORD_WEATHER: u32 = 0x1c;
/// The collision pointers the switch publishes.
const COLLISION_BSP: u32 = 0x004e_033c;
const WEATHER_BSP: u32 = 0x004e_0340;
const BSP_FOO: u32 = 0x004e_0344;
const ACTIVE_STRUCTURE: u32 = 0x004e_0348;
/// The listener table: a pointer at `0x440df0 + 0x24 * n`, first to `0x990`.
const LISTENERS: u32 = 0x0044_0df0;
const LISTENER_STRIDE: u32 = 0x24;
const LISTENERS_END: u32 = 0x990;
/// The tag data table the BSP references index.
const TAG_DATA: u32 = 0x004e_3b44;
/// The fog pair copied to the camera globals on every switch.
const FOG: [u32; 2] = [0x0048_5ab0, 0x0048_5ab4];
const FOG_OUT: [u32; 2] = [0x004e_6398, 0x004e_639c];

/// `STRUCTURE_BSP_ACTIVATE` `0x00137d40`.
const ACTIVATE: u32 = 0x0013_7d40;
/// `STRUCTURE_BSP_DEACTIVATE` `0x00137da0`.
const DEACTIVATE: u32 = 0x0013_7da0;
/// The structure record's BSP tag data release.
const UNLOAD: u32 = 0x0012_2bc0;
/// The structure record's BSP load; AL is the success.
const LOAD: u32 = 0x0012_2b40;
/// The BSP tag's child reference walk after a load.
const TAG_REFERENCE: u32 = 0x0016_e2c0;

/// The retail PC after each call the port makes: the sites the hook
/// resumes at.
pub const SITES: &[u32] = &[
    AFTER_LISTENER,
    AFTER_DEACTIVATE,
    AFTER_UNLOAD,
    AFTER_LOAD,
    AFTER_TAG_REFERENCE,
    AFTER_ACTIVATE,
];
const AFTER_LISTENER: u32 = 0x0011_c21d;
const AFTER_DEACTIVATE: u32 = 0x0011_c23f;
const AFTER_UNLOAD: u32 = 0x0011_c280;
const AFTER_LOAD: u32 = 0x0011_c2e9;
const AFTER_TAG_REFERENCE: u32 = 0x0011_c2f5;
const AFTER_ACTIVATE: u32 = 0x0011_c34a;

fn call(c: &mut CpuAbi, g: &mut impl Memory, target: u32, site: u32) -> Result<TransferAbi, GuestFault> {
    push(c, g, site)?;
    Ok(TransferAbi::call(target, site))
}

/// The low 16 bits of a register as a signed index's stride product.
fn record_of(index: u32, records: u32) -> u32 {
    (index as i16 as i32 as u32)
        .wrapping_mul(RECORD_STRIDE)
        .wrapping_add(records)
}

/// `bp` is the requested BSP (EBP), `bx` the loaded one (BX).
fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    let game_globals = g.u32(GAME_GLOBALS)?;
    c.eax = game_globals;
    push(c, g, c.ebx)?;
    c.ebx = u32::from(g.u16(game_globals + 2)?);
    push(c, g, c.ebp)?;
    // mov ebp, [esp+0Ch]: the full first argument word.
    c.ebp = g.u32(c.esp + 0xC)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    // xor al, al; xor edi, edi
    c.eax &= !0xff;
    c.edi = 0;
    // mov [esp+14h], ebx
    let bp = c.ebp & 0xffff;
    g.set_u32(c.esp + 0x14, c.ebx)?;
    if bp != 0xffff {
        // cmp bp, di; jl
        if (bp as i16) < 0 {
            sub_flags(c, bp, 0, 16);
            return failed(c, g);
        }
        // edx = [STRUCTURE]; esi = [edx+210]; movsx ecx, bp; cmp ecx, esi; jge
        c.edx = g.u32(STRUCTURE)?;
        c.esi = g.u32(c.edx + RECORDS_COUNT)?;
        c.ecx = bp as i16 as i32 as u32;
        if (c.ecx as i32) >= (c.esi as i32) {
            sub_flags(c, c.ecx, c.esi, 32);
            return failed(c, g);
        }
    }
    // cx = [ACTIVE_BSP]; cmp cx, bp; cmp bx, bp; both equal: AL 1
    c.ecx = u32::from(g.u16(ACTIVE_BSP)?);
    if c.ecx & 0xffff == bp && c.ebx & 0xffff == bp {
        sub_flags(c, c.ebx & 0xffff, bp, 16);
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        c.eax = (c.eax & !0xff) | 1;
        c.ebx = pop(c, g)?;
        return ret(g, c, 8);
    }
    // xor esi, esi; the listener loop.
    c.esi = 0;
    listeners(c, g)
}

/// The listener loop: each table entry's callback runs with the requested
/// BSP on the stack; a null entry is skipped.
fn listeners(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    loop {
        // add esi, 24h; cmp esi, 990h; jb
        if c.esi >= LISTENERS_END {
            return deactivate(c, g);
        }
        c.eax = g.u32(c.esi + LISTENERS)?;
        // cmp eax, edi; je
        if c.eax != 0 {
            push(c, g, c.ebp)?;
            return call(c, g, c.eax, AFTER_LISTENER);
        }
        c.esi = c.esi.wrapping_add(LISTENER_STRIDE);
    }
}

/// `0x11c21d`: a listener returned. Reload CX and continue the loop.
fn after_listener(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // mov cx, [ACTIVE_BSP]
    c.ecx = u32::from(g.u16(ACTIVE_BSP)?);
    c.esi = c.esi.wrapping_add(LISTENER_STRIDE);
    listeners(c, g)
}

/// `0x11c22f`: deactivate the old loaded BSP when it differs from the new.
fn deactivate(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // cmp bx, 0FFFFh; je; cmp bx, bp; je
    if c.ebx & 0xffff != 0xffff && c.ebx & 0xffff != c.ebp & 0xffff {
        return call(c, g, DEACTIVATE, AFTER_DEACTIVATE);
    }
    deactivate_done(c, g)
}

/// `0x11c23f`: the deactivate callout returned.
fn deactivate_done(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // eax = [GAME_GLOBALS]; cx = [eax+2]; mov [esp+14h], cx; cx = [ACTIVE_BSP]
    c.eax = g.u32(GAME_GLOBALS)?;
    c.ecx = u32::from(g.u16(c.eax + 2)?);
    g.set_u32(c.esp + 0x14, c.ecx)?;
    c.ecx = u32::from(g.u16(ACTIVE_BSP)?);
    unload(c, g)
}

/// `0x11c254`: release the old active BSP's tag data when asked to.
fn unload(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // cmp cx, 0FFFFh; je; cmp cx, bp; je
    if c.ecx & 0xffff != 0xffff && c.ecx & 0xffff != c.ebp & 0xffff {
        // mov al, [esp+18h]; test al, al; je
        c.eax = (c.eax & !0xff) | u32::from(g.u8(c.esp + 0x18)?);
        if c.eax & 0xff != 0 {
            c.edx = g.u32(STRUCTURE)?;
            c.eax = g.u32(c.edx + RECORDS)?;
            c.edi = record_of(c.ecx, c.eax);
            return call(c, g, UNLOAD, AFTER_UNLOAD);
        }
        c.edi = 0;
        return clear_active(c, g);
    }
    publish(c, g)
}

/// `0x11c280`: the unload callout returned; EDI clears.
fn after_unload(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // xor edi, edi
    c.edi = 0;
    clear_active(c, g)
}

/// `0x11c282`: deactivate the active BSP and clear the published pointers.
fn clear_active(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // or cx, 0FFFFh; mov [ACTIVE_BSP], cx
    c.ecx |= 0xffff;
    g.set_u16(ACTIVE_BSP, c.ecx as u16)?;
    for at in [ACTIVE_STRUCTURE, BSP_FOO, WEATHER_BSP, COLLISION_BSP] {
        g.set_u32(at, c.edi)?;
    }
    publish(c, g)
}

/// `0x11c2a5`: when the active BSP now is the requested one, finish;
/// otherwise load its record.
fn publish(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // cmp cx, bp; mov bl, 1; je
    c.ebx = (c.ebx & !0xff) | 1;
    if c.ecx & 0xffff == c.ebp & 0xffff {
        return activate(c, g);
    }
    // eax = [STRUCTURE]; edx = [eax+214]; esi = movsx(bp) * 44h + edx; eax = esi
    c.eax = g.u32(STRUCTURE)?;
    c.edx = g.u32(c.eax + RECORDS)?;
    c.esi = record_of(c.ebp, c.edx);
    c.eax = c.esi;
    for at in [ACTIVE_STRUCTURE, BSP_FOO, WEATHER_BSP, COLLISION_BSP] {
        g.set_u32(at, c.edi)?;
    }
    g.set_u16(ACTIVE_BSP, c.ebp as u16)?;
    call(c, g, LOAD, AFTER_LOAD)
}

/// `0x11c2e9`: the load callout returned; AL is the success.
fn after_load(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // test al, al; je 0x11c36b
    if c.eax & 0xff == 0 {
        // mov word [ACTIVE_BSP], 0FFFFh; xor bl, bl; jmp 0x11c34a
        g.set_u16(ACTIVE_BSP, 0xffff)?;
        c.ebx &= !0xff;
        logic_flags(c, 0);
        return epilogue(c, g);
    }
    // eax = [esi+14h]
    c.eax = g.u32(c.esi + RECORD_BSP)?;
    call(c, g, TAG_REFERENCE, AFTER_TAG_REFERENCE)
}

/// `0x11c2f5`: the reference walk returned; publish the loaded BSP.
fn publish_loaded(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // eax = [esi+1ch]; ecx = [TAG_DATA]; cmp eax, -1; je
    c.eax = g.u32(c.esi + RECORD_WEATHER)?;
    c.ecx = g.u32(TAG_DATA)?;
    if c.eax != u32::MAX {
        // and eax, 0FFFFh; shl eax, 4; edx = [eax+ecx+8]; mov [BSP_FOO], edx
        let slot = (c.eax & 0xffff) << 4;
        c.edx = g.u32(slot.wrapping_add(c.ecx).wrapping_add(8))?;
        g.set_u32(BSP_FOO, c.edx)?;
    } else {
        g.set_u32(BSP_FOO, c.edi)?;
    }
    // eax = [esi+14h]; and eax, 0FFFFh; shl eax, 4; eax = [eax+ecx+8]
    c.eax = g.u32(c.esi + RECORD_BSP)?;
    let slot = (c.eax & 0xffff) << 4;
    c.eax = g.u32(slot.wrapping_add(c.ecx).wrapping_add(8))?;
    // mov [ACTIVE_STRUCTURE], eax; eax = [eax+18h]
    g.set_u32(ACTIVE_STRUCTURE, c.eax)?;
    c.eax = g.u32(c.eax + 0x18)?;
    // mov [WEATHER_BSP], eax; mov [COLLISION_BSP], eax
    g.set_u32(WEATHER_BSP, c.eax)?;
    g.set_u32(COLLISION_BSP, c.eax)?;
    activate(c, g)
}

/// `0x11c33e`: activate when the stored loaded word differs from the new
/// BSP; the compare is the exit's flag producer when no call runs.
fn activate(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    // cmp [esp+14h], bp; je
    let stored = g.u32(c.esp + 0x14)?;
    if stored & 0xffff != c.ebp & 0xffff {
        return call(c, g, ACTIVATE, AFTER_ACTIVATE);
    }
    sub_flags(c, stored & 0xffff, c.ebp & 0xffff, 16);
    epilogue(c, g)
}

/// `0x11c34a`: the fog copy, AL and the frame.
fn epilogue(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    c.ecx = g.u32(FOG[0])?;
    c.edx = g.u32(FOG[1])?;
    g.set_u32(FOG_OUT[0], c.ecx)?;
    g.set_u32(FOG_OUT[1], c.edx)?;
    // mov al, bl
    c.eax = (c.eax & !0xff) | (c.ebx & 0xff);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(g, c, 8)
}

/// `0x11c364`: AL stays zero; the flags are the caller's last compare's.
fn failed(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(g, c, 8)
}

/// The switch, from its entry or from a resume site after one of its
/// calls. Registers and stack are the guest's at that PC.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result<TransferAbi, GuestFault> {
    if pc == guest_layout::points::BSP_SWITCH.base {
        return entry(c, g);
    }
    if pc == AFTER_LISTENER {
        return after_listener(c, g);
    }
    if pc == AFTER_DEACTIVATE {
        return deactivate_done(c, g);
    }
    if pc == AFTER_UNLOAD {
        return after_unload(c, g);
    }
    if pc == AFTER_LOAD {
        return after_load(c, g);
    }
    if pc == AFTER_TAG_REFERENCE {
        return publish_loaded(c, g);
    }
    if pc == AFTER_ACTIVATE {
        return epilogue(c, g);
    }
    unimplemented!("collision: bsp_switch: entered at {pc:#x}")
}
