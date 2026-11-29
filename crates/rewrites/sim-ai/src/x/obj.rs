//! `x::obj`: the object core (`0xb....`) and the object-side packet init (`0x118f90`), as the AI
//! calls them.

use sim_world::Handle;

use super::{Word, call, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// `b8540` (stack 0 an object): releases the object.
pub fn fb8540(cx: &mut AiCx, object: Handle) {
    call(cx, 0xb8540, &[], &[object.raw()]);
}

/// `b9fc0` (`eax` an object, `esi` and `edi` pointers to three floats each, null to skip, written):
/// the object's forward and up vectors.
pub fn fb9fc0(cx: &mut AiCx, object: impl Word, forward: Option<&mut [f32; 3]>, up: Option<&mut [f32; 3]>) {
    let mut mem = [
        forward.as_deref().and_then(|v| vec3(Slot::Reg(Reg::Esi), *v)),
        up.as_deref().and_then(|v| vec3(Slot::Reg(Reg::Edi), *v)),
    ];
    call_mem(cx, 0xb9fc0, &[(Reg::Eax, object.word())], &[], &mut mem);
    if let (Some(v), Some(m)) = (forward, mem[0]) {
        *v = m.to_floats::<3>();
    }
    if let (Some(v), Some(m)) = (up, mem[1]) {
        *v = m.to_floats::<3>();
    }
}

/// `b9dd0` (`eax` an object, `esi` a pointer to three floats, written): the object's position.
pub fn fb9dd0(cx: &mut AiCx, object: impl Word) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 3])), None];
    call_mem(cx, 0xb9dd0, &[(Reg::Eax, object.word())], &[], &mut mem);
    mem[0].expect("the block comes back").to_floats::<3>()
}

/// `baf40` (`eax` an object word): the value the AI notes of a noticed unit.
pub fn fbaf40(cx: &mut AiCx, object: impl Word) -> u32 {
    call(cx, 0xbaf40, &[(Reg::Eax, object.word())], &[]).eax
}

/// `baf80` (`eax` an object): the object's outermost parent.
pub fn fbaf80(cx: &mut AiCx, object: Handle) -> u32 {
    call(cx, 0xbaf80, &[(Reg::Eax, object.raw())], &[]).eax
}

/// `badc0` (`eax` an object, stack 0 a type mask): whether the object's type is in the mask (`eax`
/// is the object's data, or zero).
pub fn fbadc0(cx: &mut AiCx, object: Handle, mask: impl Word) -> bool {
    call(cx, 0xbadc0, &[(Reg::Eax, object.raw())], &[mask.word()]).eax != 0
}

/// `118f90` (`edx` a pointer to twelve words, written): the empty object packet (mode
/// `0x6000086`, flags `0x400000c`, the forward vector at `+0x18`).
pub fn f118f90(cx: &mut AiCx, packet: &mut [u32; 12]) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), &*packet)), None];
    call_mem(cx, 0x118f90, &[], &[], &mut mem);
    packet.copy_from_slice(&mem[0].expect("the block comes back").words[..12]);
}

/// `df5f0` (`eax` an object, `ecx` a pointer to three floats, written; stack 0 and 1 pointers to
/// a float each, written): the point an actor aims at on the object (its position, raised by its
/// definition's height unless a flag says otherwise), and two floats: the height the point
/// stands above the ground and the object's radius, as `1c8940` stores them.
pub fn fdf5f0(cx: &mut AiCx, object: impl Word) -> ([f32; 3], f32, f32) {
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])),
        Some(Mem::new(Slot::Stack(0), &[0])),
        Some(Mem::new(Slot::Stack(1), &[0])),
    ];
    call_mem(cx, 0xdf5f0, &[(Reg::Eax, object.word())], &[], &mut mem);
    let out = |i: usize| mem[i].expect("the block comes back");
    (out(0).to_floats::<3>(), f32::from_bits(out(1).words[0]), f32::from_bits(out(2).words[0]))
}
