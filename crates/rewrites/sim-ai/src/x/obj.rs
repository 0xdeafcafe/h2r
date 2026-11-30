//! `x::obj`: the object core (`0xb....`) and the object-side packet init (`0x118f90`), as the AI
//! calls them.

use sim_world::Handle;

use super::{Word, call, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

/// `b8540` (stack 0 an object): releases the object.
pub async fn fb8540(cx: &mut AiCx<'_>, object: Handle) {
    call(cx, 0xb8540, &[], &[object.raw()]).await;
}

/// `b9fc0` (`eax` an object, `esi` and `edi` pointers to three floats each, null to skip, written):
/// the object's forward and up vectors.
pub async fn fb9fc0(cx: &mut AiCx<'_>, object: impl Word, forward: Option<&mut [f32; 3]>, up: Option<&mut [f32; 3]>) {
    let mut mem = [
        forward.as_deref().and_then(|v| vec3(Slot::Reg(Reg::Esi), *v)),
        up.as_deref().and_then(|v| vec3(Slot::Reg(Reg::Edi), *v)),
    ];
    call_mem(cx, 0xb9fc0, &[(Reg::Eax, object.word())], &[], &mut mem).await;
    if let (Some(v), Some(m)) = (forward, mem[0].as_ref()) {
        *v = m.to_floats::<3>();
    }
    if let (Some(v), Some(m)) = (up, mem[1].as_ref()) {
        *v = m.to_floats::<3>();
    }
}

/// `b9dd0` (`eax` an object, `esi` a pointer to three floats, written): the object's position.
pub async fn fb9dd0(cx: &mut AiCx<'_>, object: impl Word) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 3])), None];
    call_mem(cx, 0xb9dd0, &[(Reg::Eax, object.word())], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `baf40` (`eax` an object word): the value the AI notes of a noticed unit.
pub async fn fbaf40(cx: &mut AiCx<'_>, object: impl Word) -> u32 {
    call(cx, 0xbaf40, &[(Reg::Eax, object.word())], &[]).await.eax
}

/// `baf80` (`ecx` an object): the object's outermost parent.
pub async fn fbaf80(cx: &mut AiCx<'_>, object: Handle) -> u32 {
    call(cx, 0xbaf80, &[(Reg::Ecx, object.raw())], &[]).await.eax
}

/// `badc0` (`eax` an object, stack 0 a type mask): whether the object's type is in the mask (`eax`
/// is the object's data, or zero).
pub async fn fbadc0(cx: &mut AiCx<'_>, object: Handle, mask: impl Word) -> bool {
    call(cx, 0xbadc0, &[(Reg::Eax, object.raw())], &[mask.word()]).await.eax != 0
}

/// `b8d30` (`ebx` a pointer to the `27`-word result, written; `cl` zero; stack: a unit, `0x40000bd`, 1): the
/// unit's marker, `eax` the count it found. Words `24` to `26` of the result are its position.
pub async fn fb8d30(cx: &mut AiCx<'_>, unit: u32, flags: u32) -> ([u32; 27], i16) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &[0; 27]))];
    let ret = call_mem(cx, 0xb8d30, &[(Reg::Ecx, 0)], &[unit, flags, 1], &mut mem).await;
    let mut out = [0u32; 27];
    out.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..27]);
    (out, ret.eax as i16)
}

/// `b9a90` (`ebx` an object): the object's release of what it holds (a swarm object that has waited).
pub async fn fb9a90(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0xb9a90, &[(Reg::Ebx, object)], &[]).await;
}

/// `cbd80` (stack 0 an object, stack 1 a pointer to a word that starts at `out`, written): the unit
/// seated in the object, none when there is no such; `out` is the handle it leaves in the word.
pub async fn fcbd80(cx: &mut AiCx<'_>, object: u32, out: &mut u32) -> u32 {
    let mut mem = [None, Some(Mem::new(Slot::Stack(1), &[*out]))];
    let ret = call_mem(cx, 0xcbd80, &[], &[object], &mut mem).await;
    *out = mem[1].as_ref().expect("the word comes back").words[0];
    ret.eax
}

/// `118f90` (`edx` a pointer to twelve words, written): the empty object packet (mode
/// `0x6000086`, flags `0x400000c`, the forward vector at `+0x18`).
pub async fn f118f90(cx: &mut AiCx<'_>, packet: &mut [u32; 12]) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), &*packet)), None];
    call_mem(cx, 0x118f90, &[], &[], &mut mem).await;
    packet.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..12]);
}

/// `df5f0` (`eax` an object, `ecx` a pointer to three floats, written; stack 0 and 1 pointers to
/// a float each, written): the point an actor aims at on the object (its position, raised by its
/// definition's height unless a flag says otherwise), and two floats: the height the point
/// stands above the ground and the object's radius, as `1c8940` stores them.
pub async fn fdf5f0(cx: &mut AiCx<'_>, object: impl Word) -> ([f32; 3], f32, f32) {
    let mut mem = [
        Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])),
        Some(Mem::new(Slot::Stack(0), &[0])),
        Some(Mem::new(Slot::Stack(1), &[0])),
    ];
    call_mem(cx, 0xdf5f0, &[(Reg::Eax, object.word())], &[], &mut mem).await;
    let out = |i: usize| mem[i].as_ref().expect("the block comes back");
    (out(0).to_floats::<3>(), f32::from_bits(out(1).words[0]), f32::from_bits(out(2).words[0]))
}

/// `1b9190` (`ecx` an object, `edi` a pointer to a word, written): walks the object's children (the
/// head at `+0x10`, each next at `+0xc`) for the first biped (kind byte `+0xaa` zero) whose word
/// `+0x13c` is not none; the word gets its handle, none (all ones) when it finds no such.
pub async fn f1b9190(cx: &mut AiCx<'_>, object: u32) -> u32 {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edi), &[u32::MAX]))];
    call_mem(cx, 0x1b9190, &[(Reg::Ecx, object)], &[], &mut mem).await;
    mem[0].as_ref().expect("the word comes back").words[0]
}

/// `ba1d0` (`eax` an object, `ecx` a pointer to three floats, written, stack 0 a second such pointer,
/// null here): the object's forward vector, taken from its root object's. The AI's callers pass
/// no second pointer.
pub async fn fba1d0(cx: &mut AiCx<'_>, object: impl Word) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])), None];
    call_mem(cx, 0xba1d0, &[(Reg::Eax, object.word())], &[0], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `b9ef0` (`eax` an object, `ecx` a pointer to three floats, written): the object's position taken from its
/// outermost parent's frame.
pub async fn fb9ef0(cx: &mut AiCx<'_>, object: u32) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3]))];
    call_mem(cx, 0xb9ef0, &[(Reg::Eax, object)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `b7360` (`eax` an object): the object's body flag update that follows a flag write at `+0x10a`.
pub async fn fb7360(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0xb7360, &[(Reg::Eax, object)], &[]).await;
}

/// `b83b0` (stack 0 an object, stack 1 a flag): the object's first release step.
pub async fn fb83b0(cx: &mut AiCx<'_>, object: u32, flag: u32) {
    call(cx, 0xb83b0, &[], &[object, flag]).await;
}

/// `b8460` (stack 0 an object, stack 1 a flag): the object's second release step.
pub async fn fb8460(cx: &mut AiCx<'_>, object: u32, flag: u32) {
    call(cx, 0xb8460, &[], &[object, flag]).await;
}

/// `b58c0` (stack 0 a word, stack 1 a mask): queues the object word's effect.
pub async fn fb58c0(cx: &mut AiCx<'_>, word: u32, mask: u32) {
    call(cx, 0xb58c0, &[], &[word, mask]).await;
}

/// `cb500` (stack: the unit, four words, a pointer to three floats, written; `ret` by the callee): the unit's
/// position for the four words `1e3b00` was given.
pub async fn fcb500(cx: &mut AiCx<'_>, unit: u32, words: [u32; 4]) -> [f32; 3] {
    let stack = [unit, words[0], words[1], words[2], words[3], 0];
    let mut mem = [Some(Mem::new(Slot::Stack(5), &[0; 3]))];
    call_mem(cx, 0xcb500, &[], &stack, &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `cb500` as `1e3b00` gives it a vector: stack 1 is the mode, stack 2 a pointer to three floats the callee reads
/// (`vec`, put in guest scratch), the others zero; the position comes back through the pointer in stack 5.
pub async fn fcb500_vec(cx: &mut AiCx<'_>, unit: u32, mode: u32, vec: [f32; 3]) -> [f32; 3] {
    let stack = [unit, mode, 0, 0, 0, 0];
    let mut mem = [Some(Mem::floats(Slot::Stack(2), &vec)), Some(Mem::new(Slot::Stack(5), &[0; 3]))];
    call_mem(cx, 0xcb500, &[], &stack, &mut mem).await;
    mem[1].as_ref().expect("the block comes back").to_floats::<3>()
}

/// The words of an object placement block: `b7930` fills it, the AI sets fields and `b7b40` makes the object of it.
pub const PLACEMENT_WORDS: usize = 48;

/// `b7930` (`esi` a pointer to the placement block, written; stack 0 a definition tag, stack 1 an owner, stack 2 a flag,
/// `ret 0xc`): begins the placement of an object of the definition.
pub async fn fb7930(cx: &mut AiCx<'_>, definition: u32, owner: u32, flag: u32) -> [u32; PLACEMENT_WORDS] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; PLACEMENT_WORDS])), None];
    call_mem(cx, 0xb7930, &[], &[definition, owner, flag], &mut mem).await;
    let mut out = [0u32; PLACEMENT_WORDS];
    out.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..PLACEMENT_WORDS]);
    out
}

/// `b7b40` (stack 0 a pointer to the placement block): makes the object the placement describes; its handle, none
/// when it cannot be made.
pub async fn fb7b40(cx: &mut AiCx<'_>, placement: &mut [u32; PLACEMENT_WORDS]) -> u32 {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &*placement)), None];
    let ret = call_mem(cx, 0xb7b40, &[], &[0], &mut mem).await;
    placement.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..PLACEMENT_WORDS]);
    ret.eax
}

/// `a7b30` (`edi` an object): the creation scope's close after a placement; `1e0850` hands it the unit it made,
/// or none.
pub async fn fa7b30(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0xa7b30, &[(Reg::Edi, object)], &[]).await;
}

/// `b9c60` (`eax` a unit, stack 0 a flag): sets the unit's hold flag.
pub async fn fb9c60(cx: &mut AiCx<'_>, unit: u32, flag: u32) {
    call(cx, 0xb9c60, &[(Reg::Eax, unit)], &[flag]).await;
}

/// `11dfb0` (`eax` a pointer to three angles, `edx` a pointer to three floats, written, `ecx` a pointer to three
/// floats, written): the forward (`edx`) and up (`ecx`) vectors of the angles.
pub async fn f11dfb0(cx: &mut AiCx<'_>, angles: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut mem = [
        Some(Mem::floats(Slot::Reg(Reg::Eax), &angles)),
        Some(Mem::new(Slot::Reg(Reg::Edx), &[0; 3])),
        Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])),
    ];
    call_mem(cx, 0x11dfb0, &[], &[], &mut mem).await;
    (mem[1].as_ref().expect("the block comes back").to_floats::<3>(), mem[2].as_ref().expect("the block comes back").to_floats::<3>())
}

/// `211640` (`edx` an object): the object's state thunk (`OBJECT_STATE_THUNK_B`).
pub async fn f211640(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0x211640, &[(Reg::Edx, object)], &[]).await;
}

/// `a7bc0` (`eax` the word at body `+0x130`, `edx` an object): lets go of what the word names.
pub async fn fa7bc0(cx: &mut AiCx<'_>, word: u32, object: u32) {
    call(cx, 0xa7bc0, &[(Reg::Eax, word), (Reg::Edx, object)], &[]).await;
}

/// `bb050` (seven stack words: the list bits, the type mask, a pointer to the location's two words, a
/// pointer to the centre, the radius, a pointer to the out list of 128 handles, its capacity; `ret 0x1c`):
/// the handles of the objects of the types in the mask that lie in the clusters round `centre`, in the
/// order the walk lists them (`ax` their count).
pub async fn fbb050(cx: &mut AiCx<'_>, bits: u32, types: u32, location: [u32; 2], centre: [f32; 3], radius: f32) -> Vec<u32> {
    let mut mem = [
        Some(Mem::new(Slot::Stack(2), &location)),
        vec3(Slot::Stack(3), centre),
        Some(Mem::new(Slot::Stack(5), &[0; 0x80])),
    ];
    let ret = call_mem(cx, 0xbb050, &[], &[bits, types, 0, 0, radius.to_bits(), 0, 0x80], &mut mem).await;
    let count = (ret.eax as i16).clamp(0, 0x80) as usize;
    mem[2].as_ref().expect("the list comes back").words[..count].to_vec()
}

/// `ba160` (`eax` an object, stack 0 a pointer to the 13-word matrix out, written; `ret 4`): the object's
/// world matrix, the scale first, then the rows of the rotation and the translation.
pub async fn fba160(cx: &mut AiCx<'_>, object: u32) -> [u32; 13] {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &[0; 13]))];
    call_mem(cx, 0xba160, &[(Reg::Eax, object)], &[0], &mut mem).await;
    let mut out = [0u32; 13];
    out.copy_from_slice(&mem[0].as_ref().expect("the matrix comes back").words[..13]);
    out
}

/// One marker as `b8d30` writes it: `0x70` bytes.
pub type Marker = [u32; 28];

/// `b8d30` (`ebx` a pointer to the records out, `cl` zero; stack: an object, the marker group's name, the
/// capacity; `ret 12`): the object's markers of that name, in 0x70-byte records (`ax` their count).
pub async fn fb8d30_list(cx: &mut AiCx<'_>, object: u32, name: u32, capacity: u32) -> Vec<Marker> {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &vec![0; capacity as usize * 28]))];
    let ret = call_mem(cx, 0xb8d30, &[(Reg::Ecx, 0)], &[object, name, capacity], &mut mem).await;
    let count = (ret.eax as i16).clamp(0, capacity as i16) as usize;
    let words = &mem[0].as_ref().expect("the records come back").words;
    (0..count)
        .map(|i| {
            let mut m = [0u32; 28];
            m.copy_from_slice(&words[i * 28..i * 28 + 28]);
            m
        })
        .collect()
}
