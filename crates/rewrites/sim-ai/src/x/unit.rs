//! `x::unit`: units (`0xc....`, `0x110....`, `0x118....`), as the AI calls them. Each
//! wrapper's doc line names the registers and stack slots the callee's prologue reads.

use sim_world::Handle;

use super::{Word, call, call_mem};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};
use crate::records::UnitControl;

/// `114b60` (`eax` a first word, stack 1 to 4 four words, stack 0 unread): a unit's
/// notice call: `(none, code, unit, 0xe, 0)` from `flocks`. It draws the seed in its callees,
/// so a seam on it declares `Rng` in `writes`. The callee's stack 0 is not read in the first
/// ninety instructions, so it is passed as 0; the mapping of the five arguments is as the
/// lane's call site has them.
pub async fn f114b60(cx: &mut AiCx<'_>, a: impl Word, code: impl Word, unit: Handle, d: impl Word, e: impl Word) {
    let stack = [0, code.word(), unit.raw(), d.word(), e.word()];
    call(cx, 0x114b60, &[(Reg::Eax, a.word())], &stack).await;
}

/// `10e9f0` (`eax` a unit, `xmm0` a float, stack 0 a float, `esi` a count): starts the unit's damage pulse.
pub async fn f10e9f0(cx: &mut AiCx<'_>, unit: u32, level: f32, scale: f32, count: u32) {
    let mut args = crate::entry::Args::none();
    args.regs[Reg::Eax as usize] = unit;
    args.regs[Reg::Esi as usize] = count;
    args.stack[0] = scale.to_bits();
    args.xmm0 = level.to_bits();
    let st = super::Stores { ai: &mut *cx.ai, objects: &mut *cx.objects, rng: &mut *cx.rng };
    cx.host.callout(0x10e9f0, &mut args, st).await;
}

/// `118e80` (`eax` a unit, `esi` a pointer to three floats, written): the unit's position vector.
pub async fn f118e80(cx: &mut AiCx<'_>, unit: Handle) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 3])), None];
    call_mem(cx, 0x118e80, &[(Reg::Eax, unit.raw())], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `c6de0` (`eax` a unit, `ecx` a pointer to the `0x7c`-byte control packet): applies the packet
/// to the unit (`UnitPart`'s `control_flags` to `control_aim_assist`).
pub async fn fc6de0(cx: &mut AiCx<'_>, unit: Handle, packet: &UnitControl) {
    let words: [u32; 31] = std::array::from_fn(|i| {
        u32::from_le_bytes([packet.bytes[i * 4], packet.bytes[i * 4 + 1], packet.bytes[i * 4 + 2], packet.bytes[i * 4 + 3]])
    });
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &words)), None];
    call_mem(cx, 0xc6de0, &[(Reg::Eax, unit.raw())], &[], &mut mem).await;
}

/// `c6ef0` (`edx` a pointer to the packet, written): the empty control packet. Typed: the
/// callee clears the `0x7c` bytes, then sets the animation mode `0x6000086`, `-1` in the words
/// at `+6`, `+0xa`, `+0xc` and the bytes at `+8`, `+9`, `-1` in the words at `+0x58`, `+0x5c`,
/// `+0x60`, and the forward vector `[[0x4687a8]]` at `+0x28`, `+0x34` and `+0x40`.
pub fn fc6ef0(_cx: &mut AiCx) -> UnitControl {
    let mut p = UnitControl::default();
    p.bytes[0..4].copy_from_slice(&0x0600_0086u32.to_le_bytes());
    p.bytes[6..8].copy_from_slice(&(-1i16).to_le_bytes());
    p.bytes[8] = 0xff;
    p.bytes[9] = 0xff;
    p.bytes[0xa..0xc].copy_from_slice(&(-1i16).to_le_bytes());
    p.bytes[0xc..0xe].copy_from_slice(&(-1i16).to_le_bytes());
    for at in [0x58, 0x5c, 0x60] {
        p.bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    }
    p.set_vector_28(crate::fp::FORWARD);
    p.set_vector_34(crate::fp::FORWARD);
    p.set_vector_40(crate::fp::FORWARD);
    p
}

/// `cbd50` (`eax` a unit, `cx` a weapon slot): the weapon handle the slot holds, none (all ones)
/// for a slot of -1.
pub async fn fcbd50(cx: &mut AiCx<'_>, unit: Handle, slot: i16) -> u32 {
    call(cx, 0xcbd50, &[(Reg::Eax, unit.raw()), (Reg::Ecx, slot.word())], &[]).await.eax
}

/// `cbf60` (stack 0 a unit, stack 1 a flag): lets the unit go, or takes it up, for the control
/// hand-off.
pub async fn fcbf60(cx: &mut AiCx<'_>, unit: Handle, flag: impl Word) {
    call(cx, 0xcbf60, &[], &[unit.raw(), flag.word()]).await;
}

/// `c6f80` (`eax` a unit, stack 0 and 1 two words): sets the unit's two timer words at `+0x1ec`
/// and `+0x1f0`.
pub async fn fc6f80(cx: &mut AiCx<'_>, unit: Handle, first: impl Word, second: impl Word) {
    call(cx, 0xc6f80, &[(Reg::Eax, unit.raw())], &[first.word(), second.word()]).await;
}

/// `110ab0` (stack 0 a unit, `ret 4`): whether the unit is in a state the AI skips (`al`).
pub async fn f110ab0(cx: &mut AiCx<'_>, unit: u32) -> bool {
    call(cx, 0x110ab0, &[], &[unit]).await.eax as u8 != 0
}

/// `e6900` (`eax` a unit, `edi` a pointer to eight words, read and written): runs the unit command the
/// block names (word 0); whether it was taken (`al`).
pub async fn fe6900(cx: &mut AiCx<'_>, unit: u32, block: &mut [u32; 8]) -> bool {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edi), &*block)), None];
    let r = call_mem(cx, 0xe6900, &[(Reg::Eax, unit)], &[], &mut mem).await;
    block.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..8]);
    r.eax as u8 != 0
}

/// `10f8f0` (`eax` an object): the word at `+8` of the element of the object's block at the offset
/// held in the body's word `+0x33e` (sign extended, plus `0x9c`), none (all ones) when the element's
/// first word is none or its word `+6` is `0xffff`. A negative offset is a named gap (retail reads
/// before the body): it answers none.
pub fn f10f8f0(cx: &mut AiCx, object: u32) -> u32 {
    let base = i32::from(crate::l2::body_u16(cx, object, 0x33e) as i16) + 0x9c;
    let Ok(at) = u32::try_from(base) else {
        return logging::gap!(u32::MAX, "sim-ai gap: 10f8f0 reads before the object body: offset {base:#x} (0x10f8f0)");
    };
    if crate::l2::body_u32(cx, object, at) == u32::MAX {
        return u32::MAX;
    }
    if crate::l2::body_u16(cx, object, at + 6) == 0xffff {
        return u32::MAX;
    }
    crate::l2::body_u32(cx, object, at + 8)
}

/// `118e10` (`eax` a unit, `esi` a pointer to three floats, written): the unit's eye position: the
/// marker `b8d30` finds, else the object's own `+0x30`.
pub async fn f118e10(cx: &mut AiCx<'_>, unit: u32) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 3])), None];
    call_mem(cx, 0x118e10, &[(Reg::Eax, unit)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `e68c0` (`ecx` a command code, stack 0 a unit): runs the unit command of that code with no operands.
pub async fn fe68c0(cx: &mut AiCx<'_>, code: u32, unit: u32) {
    call(cx, 0xe68c0, &[(Reg::Ecx, code)], &[unit]).await;
}

/// `ccff0` (stack 0 a unit): drops the unit's weapons before it is armed.
pub async fn fccff0(cx: &mut AiCx<'_>, unit: u32) {
    call(cx, 0xccff0, &[], &[unit]).await;
}

/// `cd0c0` (stack 0 a unit, stack 1 a weapon, stack 2 a mode): puts the weapon in the unit's hands as the mode says; whether
/// it was taken (`al`).
pub async fn fcd0c0(cx: &mut AiCx<'_>, unit: u32, weapon: u32, mode: u32) -> bool {
    call(cx, 0xcd0c0, &[], &[unit, weapon, mode]).await.eax as u8 != 0
}

/// `cccd0` (`eax` a unit, `edx` a grenade key, stack 0 a count): gives the unit grenades of the key.
pub async fn fcccd0(cx: &mut AiCx<'_>, unit: u32, key: i16, count: i32) {
    call(cx, 0xcccd0, &[(Reg::Eax, unit), (Reg::Edx, key.word())], &[count as u32]).await;
}

/// `d5c90` (`ecx` a unit, `edi` a pointer to a float, `ebx` a pointer to a float): sets the unit's two perception ranges.
pub async fn fd5c90(cx: &mut AiCx<'_>, unit: u32, first: f32, second: f32) {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Edi), &[first])), Some(Mem::floats(Slot::Reg(Reg::Ebx), &[second]))];
    call_mem(cx, 0xd5c90, &[(Reg::Ecx, unit)], &[], &mut mem).await;
}

/// `e5280` (`ebx` an object): the weapon object the unit holds for its seat walk, all ones for none: its child when
/// that is a unit-kind object (the bits of `+0xaa` under 3) whose `+0x24c` is the object (`cbd80`), else the
/// object's own held weapon (the byte `+0x212` indexing `+0x218`).
pub async fn fe5280(cx: &mut AiCx<'_>, object: u32) -> u32 {
    call(cx, 0xe5280, &[(Reg::Ebx, object)], &[]).await.eax
}

/// The seat walk's iterator (`UNIT_SEATS_BEGIN`'s block): the start, the end, the cursor, the parent,
/// the object the last step found (word 4) and its seat word (word 5).
pub type SeatWalk = [u32; 6];

/// `d0620` (`eax` an object, `ebx` a pointer to the six-word [`SeatWalk`], written): begins the walk over
/// the objects the root of `object` carries.
pub async fn fd0620(cx: &mut AiCx<'_>, object: u32) -> SeatWalk {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &[0; 6])), None];
    call_mem(cx, 0xd0620, &[(Reg::Eax, object)], &[], &mut mem).await;
    let mut walk = [0u32; 6];
    walk.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..6]);
    walk
}

/// `d0690` (`edx` a pointer to the [`SeatWalk`], read and written): steps the walk; whether it found an
/// object (`al`, word 4 of the walk).
pub async fn fd0690(cx: &mut AiCx<'_>, walk: &mut SeatWalk) -> bool {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), walk)), None];
    let ret = call_mem(cx, 0xd0690, &[], &[], &mut mem).await;
    walk.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..6]);
    ret.eax as u8 != 0
}

/// `c8b80` (`eax` the most entries `0x40`, `edx` a buffer of `0x40` entries of `12` bytes, written, stack 0 a unit;
/// `ret 4`): the unit's seats and the seats of the units it carries, as entries of `(unit word, seat word, a
/// pointer)`; how many (`ax`). The `(unit, seat)` of each found is returned.
pub async fn fc8b80(cx: &mut AiCx<'_>, unit: u32, max: u16) -> Vec<(u32, u16)> {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), &vec![0; 3 * usize::from(max)]))];
    let ret = call_mem(cx, 0xc8b80, &[(Reg::Eax, u32::from(max))], &[unit], &mut mem).await;
    let words = &mem[0].as_ref().expect("the block comes back").words;
    let count = (ret.eax as u16 as i16).clamp(0, max as i16) as usize;
    (0..count).map(|i| (words[3 * i], words[3 * i + 1] as u16)).collect()
}

/// `c8f60` (`eax` a unit, stack 0 a seat word; `ret 4`): the unit that sits in the seat of the unit, none (all
/// ones) when it is empty.
pub async fn fc8f60(cx: &mut AiCx<'_>, unit: u32, seat: u16) -> u32 {
    call(cx, 0xc8f60, &[(Reg::Eax, unit)], &[u32::from(seat)]).await.eax
}

/// `10f5f0` (`eax` an object): the dword at `+0x7c` of the object's animation state (the block at the body offset the
/// word `+0x12a` holds), none (all ones) when that block's dword `+0x68`, dword `+0` or word `+6` is none.
pub async fn f10f5f0(cx: &mut AiCx<'_>, object: u32) -> u32 {
    call(cx, 0x10f5f0, &[(Reg::Eax, object)], &[]).await.eax
}

/// `10f690` (`eax` an object, `edi` a pointer to a float written; the float in `xmm0`): two times of the same animation
/// state: the one written (a length, 0 when the state has no animation) and the one returned (the state's float `+0x1c`
/// scaled, 0 when it has none). The AI takes their difference as the time left.
pub async fn f10f690(cx: &mut AiCx<'_>, object: u32) -> (f32, f32) {
    let mut mem = [Some(Mem::floats(Slot::Reg(Reg::Edi), &[0.0]))];
    let ret = call_mem(cx, 0x10f690, &[(Reg::Eax, object)], &[], &mut mem).await;
    (mem[0].as_ref().expect("the block comes back").to_floats::<1>()[0], ret.float)
}
