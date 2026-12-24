//! `x::obj`: the object core (`0xb....`) and the object-side packet init (`0x118f90`), as the AI
//! calls them.

use sim_world::Handle;

use super::{Word, call, call_mem, vec3};
use crate::cx::AiCx;
use crate::entry::{Mem, Reg, Slot};

mod origin;

pub use origin::object_origin;

/// `b8540` (stack 0 an object): releases the object.
pub async fn object_delete(cx: &mut AiCx<'_>, object: Handle) {
    call(cx, 0xb8540, &[], &[object.raw()]).await;
}

/// `b9fc0` (`eax` an object, `esi` and `edi` pointers to three floats each, null to skip, written):
/// the object's forward and up vectors. Use the guest only for data outside the table.
pub async fn object_get_orientation(cx: &mut AiCx<'_>, object: impl Word, mut forward: Option<&mut [f32; 3]>, mut up: Option<&mut [f32; 3]>) {
    let object = object.word();
    if origin::object_basis(cx.objects, object, forward.as_deref_mut(), up.as_deref_mut()).is_some() {
        return;
    }
    let mut mem = [
        forward.as_deref().and_then(|v| vec3(Slot::Reg(Reg::Esi), *v)),
        up.as_deref().and_then(|v| vec3(Slot::Reg(Reg::Edi), *v)),
    ];
    call_mem(cx, 0xb9fc0, &[(Reg::Eax, object)], &[], &mut mem).await;
    if let (Some(v), Some(m)) = (forward, mem[0].as_ref()) {
        *v = m.to_floats::<3>();
    }
    if let (Some(v), Some(m)) = (up, mem[1].as_ref()) {
        *v = m.to_floats::<3>();
    }
}

/// `b9dd0` (`eax` an object, `esi` a pointer to three floats, written): the object's position. Read from the AI's own
/// object table when it holds what the original reads ([`object_origin`]), with the original's arithmetic; else it is a guest call. Every caller shares this one read.
pub async fn object_get_origin(cx: &mut AiCx<'_>, object: impl Word) -> [f32; 3] {
    let object = object.word();
    if let Some(at) = object_origin(&*cx.objects, object) {
        return at.map(f32::from_bits);
    }
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 3])), None];
    call_mem(cx, 0xb9dd0, &[(Reg::Eax, object)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `baf80` (`ecx` an object): the object's outermost parent.
pub async fn object_get_ultimate_parent(cx: &mut AiCx<'_>, object: Handle) -> u32 {
    if let Some(parent) = origin::object_ultimate_parent(cx.objects, object.raw()) {
        return parent;
    }
    call(cx, 0xbaf80, &[(Reg::Ecx, object.raw())], &[]).await.eax
}

/// `badc0` (`eax` an object, stack 0 a type mask): whether the object's type is in the mask (`eax`
/// is the object's data, or zero).
pub async fn object_try_and_get_and_verify_type(cx: &mut AiCx<'_>, object: Handle, mask: impl Word) -> bool {
    call(cx, 0xbadc0, &[(Reg::Eax, object.raw())], &[mask.word()]).await.eax != 0
}

/// The little-endian bytes of `words`.
pub(crate) fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// `bytes` as words, into `words`.
pub(crate) fn bytes_to_words(bytes: &[u8], words: &mut [u32]) {
    for (w, c) in words.iter_mut().zip(bytes.chunks_exact(4)) {
        *w = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    }
}

/// `b8d30` (`ebx` a pointer to the `27`-word result, written; `cl` zero; stack: a unit, `0x40000bd`, 1): the
/// unit's marker, `eax` the count it found. Words `24` to `26` of the result are its position. The host answers it
/// over the AI's own objects when it can ([`Host::marker_lookup`](super::Host::marker_lookup)); else it is a guest
/// call.
pub async fn internal_object_get_markers_by_string_id(cx: &mut AiCx<'_>, unit: u32, flags: u32) -> ([u32; 27], i16) {
    let mut bytes = [0u8; 0x70];
    if let Some(eax) = cx.host.marker_lookup(&*cx.objects, unit, flags, 1, None, &mut bytes) {
        let mut out = [0u32; 27];
        bytes_to_words(&bytes, &mut out);
        return (out, eax as i16);
    }
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &[0; 27]))];
    let ret = call_mem(cx, 0xb8d30, &[(Reg::Ecx, 0)], &[unit, flags, 1], &mut mem).await;
    let mut out = [0u32; 27];
    out.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..27]);
    (out, ret.eax as i16)
}

/// `b8d30` with room for `count` results (`ebx` a guest pointer to `count` records of `0x70` bytes, written; `cl` zero;
/// stack: a unit, the flags, the count): the markers of the unit the flags name, `eax` how many it found. The records
/// the host's lookup writes go to the guest's buffer as the changed span of what it held.
pub async fn fb8d30_into(cx: &mut AiCx<'_>, unit: u32, flags: u32, count: u32, buffer: u32) -> i16 {
    let room = usize::try_from(count as i16).unwrap_or(0);
    if (1..=0x400).contains(&room) {
        let mut held = vec![0u8; room * 0x70];
        cx.mem_read(buffer, &mut held);
        let mut bytes = held.clone();
        if let Some(eax) = cx.host.marker_lookup(&*cx.objects, unit, flags, count, Some(buffer), &mut bytes) {
            if let Some(first) = bytes.iter().zip(&held).position(|(a, b)| a != b) {
                let last = bytes.iter().zip(&held).rposition(|(a, b)| a != b).expect("a first difference has a last");
                cx.mem_write(buffer.wrapping_add(first as u32), &bytes[first..=last]);
            }
            return eax as i16;
        }
    }
    call(cx, 0xb8d30, &[(Reg::Ecx, 0), (Reg::Ebx, buffer)], &[unit, flags, count]).await.eax as i16
}

/// `b9a90` (`ebx` an object): the object's release of what it holds (a swarm object that has waited).
pub async fn object_detach(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0xb9a90, &[(Reg::Ebx, object)], &[]).await;
}

/// `cbd80` (stack 0 an object, stack 1 a pointer to a word that starts at `out`, written): the unit
/// seated in the object, none when there is no such; `out` is the handle it leaves in the word.
pub async fn unit_get_active_primary_weapon(cx: &mut AiCx<'_>, object: u32, out: &mut u32) -> u32 {
    let mut mem = [None, Some(Mem::new(Slot::Stack(1), &[*out]))];
    let ret = call_mem(cx, 0xcbd80, &[], &[object], &mut mem).await;
    *out = mem[1].as_ref().expect("the word comes back").words[0];
    ret.eax
}

/// `118f90` (`edx` a pointer to twelve words, written): the empty object packet (mode
/// `0x6000086`, flags `0x400000c`, the forward vector at `+0x18`).
pub async fn creature_control_clear(cx: &mut AiCx<'_>, packet: &mut [u32; 12]) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edx), &*packet)), None];
    call_mem(cx, 0x118f90, &[], &[], &mut mem).await;
    packet.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..12]);
}

/// `df5f0` (`eax` an object, `ecx` a pointer to three floats, written; stack 0 and 1 pointers to
/// a float each, written): the point an actor aims at on the object (its position, raised by its
/// definition's height unless a flag says otherwise), and two floats: the height the point
/// stands above the ground and the object's radius, as `1c8940` stores them.
pub async fn biped_get_physics_pill_from_definition(cx: &mut AiCx<'_>, object: impl Word) -> ([f32; 3], f32, f32) {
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
pub async fn vehicle_player_occupant(cx: &mut AiCx<'_>, object: u32) -> u32 {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Edi), &[u32::MAX]))];
    call_mem(cx, 0x1b9190, &[(Reg::Ecx, object)], &[], &mut mem).await;
    mem[0].as_ref().expect("the word comes back").words[0]
}

/// `ba1d0` (`eax` an object, `ecx` a pointer to three floats, written, stack 0 a second such pointer,
/// null here): the object's forward vector, taken from its root object's. The AI's callers pass
/// no second pointer.
pub async fn object_get_velocities(cx: &mut AiCx<'_>, object: impl Word) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])), None];
    call_mem(cx, 0xba1d0, &[(Reg::Eax, object.word())], &[0], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `b9ef0` (`eax` an object, `ecx` a pointer to three floats, written): the object's position taken from its
/// outermost parent's frame.
pub async fn object_get_center_of_mass(cx: &mut AiCx<'_>, object: u32) -> [f32; 3] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3]))];
    call_mem(cx, 0xb9ef0, &[(Reg::Eax, object)], &[], &mut mem).await;
    mem[0].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `b7360` (`eax` an object): the object's body flag update that follows a flag write at `+0x10a`.
pub async fn object_wake(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0xb7360, &[(Reg::Eax, object)], &[]).await;
}

/// `b83b0` (stack 0 an object, stack 1 a flag): the object's first release step.
pub async fn object_pre_delete_recursive(cx: &mut AiCx<'_>, object: u32, flag: u32) {
    call(cx, 0xb83b0, &[], &[object, flag]).await;
}

/// `b8460` (stack 0 an object, stack 1 a flag): the object's second release step.
pub async fn object_delete_recursive(cx: &mut AiCx<'_>, object: u32, flag: u32) {
    call(cx, 0xb8460, &[], &[object, flag]).await;
}

/// `b58c0` (stack 0 a word, stack 1 a mask): queues the object word's effect.
pub async fn simulation_entity_update(cx: &mut AiCx<'_>, word: u32, mask: u32) {
    call(cx, 0xb58c0, &[], &[word, mask]).await;
}

/// `cb500` (stack: the unit, four words, a pointer to three floats, written; `ret` by the callee): the unit's
/// position for the four words `1e3b00` was given.
pub async fn unit_estimate_position(cx: &mut AiCx<'_>, unit: u32, words: [u32; 4]) -> [f32; 3] {
    fcb500_local(cx, unit, words, None).await
}

/// `cb500` as [`unit_estimate_position`], with the third of the four words (stack 3) a pointer to a vector the port holds: `local`
/// is that vector, passed by address in place of the word.
pub async fn fcb500_local(cx: &mut AiCx<'_>, unit: u32, words: [u32; 4], local: Option<[f32; 3]>) -> [f32; 3] {
    let stack = [unit, words[0], words[1], words[2], words[3], 0];
    let mut mem = [Some(Mem::new(Slot::Stack(5), &[0; 3])), local.and_then(|v| vec3(Slot::Stack(3), v))];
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
pub async fn object_placement_data_new(cx: &mut AiCx<'_>, definition: u32, owner: u32, flag: u32) -> [u32; PLACEMENT_WORDS] {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; PLACEMENT_WORDS])), None];
    call_mem(cx, 0xb7930, &[], &[definition, owner, flag], &mut mem).await;
    let mut out = [0u32; PLACEMENT_WORDS];
    out.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..PLACEMENT_WORDS]);
    out
}

/// `b7b40` (stack 0 a pointer to the placement block): makes the object the placement describes; its handle, none
/// when it cannot be made.
pub async fn object_new(cx: &mut AiCx<'_>, placement: &mut [u32; PLACEMENT_WORDS]) -> u32 {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &*placement)), None];
    let ret = call_mem(cx, 0xb7b40, &[], &[0], &mut mem).await;
    placement.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..PLACEMENT_WORDS]);
    ret.eax
}

/// `a7b30` (`edi` an object): the creation scope's close after a placement; `1e0850` hands it the unit it made,
/// or none.
pub async fn simulation_action_actor_create(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0xa7b30, &[(Reg::Edi, object)], &[]).await;
}

/// `b9c60` (`eax` a unit, stack 0 a flag): sets the unit's hold flag.
pub async fn object_set_hidden(cx: &mut AiCx<'_>, unit: u32, flag: u32) {
    call(cx, 0xb9c60, &[(Reg::Eax, unit)], &[flag]).await;
}

/// `11dfb0` (`eax` a pointer to three angles, `edx` a pointer to three floats, written, `ecx` a pointer to three
/// floats, written): the forward (`edx`) and up (`ecx`) vectors of the angles.
pub async fn vectors3d_from_euler_angles2d(cx: &mut AiCx<'_>, angles: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut mem = [
        Some(Mem::floats(Slot::Reg(Reg::Eax), &angles)),
        Some(Mem::new(Slot::Reg(Reg::Edx), &[0; 3])),
        Some(Mem::new(Slot::Reg(Reg::Ecx), &[0; 3])),
    ];
    call_mem(cx, 0x11dfb0, &[], &[], &mut mem).await;
    (mem[1].as_ref().expect("the block comes back").to_floats::<3>(), mem[2].as_ref().expect("the block comes back").to_floats::<3>())
}

/// `211640` (`edx` an object): the object's state thunk (`OBJECT_STATE_THUNK_B`).
pub async fn ai_handle_creature_delete(cx: &mut AiCx<'_>, object: u32) {
    call(cx, 0x211640, &[(Reg::Edx, object)], &[]).await;
}

/// `a7bc0` (`eax` the word at body `+0x130`, `edx` an object): lets go of what the word names.
pub async fn simulation_action_actor_died(cx: &mut AiCx<'_>, word: u32, object: u32) {
    call(cx, 0xa7bc0, &[(Reg::Eax, word), (Reg::Edx, object)], &[]).await;
}

/// `bb050` (seven stack words: the list bits, the type mask, a pointer to the location's two words, a
/// pointer to the centre, the radius, a pointer to the out list of 128 handles, its capacity; `ret 0x1c`):
/// the handles of the objects of the types in the mask that lie in the clusters round `centre`, in the
/// order the walk lists them (`ax` their count).
pub async fn objects_in_sphere(cx: &mut AiCx<'_>, bits: u32, types: u32, location: [u32; 2], centre: [f32; 3], radius: f32) -> Vec<u32> {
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
pub async fn object_get_world_matrix(cx: &mut AiCx<'_>, object: u32) -> [u32; 13] {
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
    let mut bytes = vec![0u8; capacity as usize * 0x70];
    let (eax, words) = match cx.host.marker_lookup(&*cx.objects, object, name, capacity, None, &mut bytes) {
        Some(eax) => {
            let mut words = vec![0u32; capacity as usize * 28];
            bytes_to_words(&bytes, &mut words);
            (eax, words)
        }
        None => {
            let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &vec![0; capacity as usize * 28]))];
            let ret = call_mem(cx, 0xb8d30, &[(Reg::Ecx, 0)], &[object, name, capacity], &mut mem).await;
            (ret.eax, mem[0].take().expect("the records come back").words)
        }
    };
    let count = (eax as i16).clamp(0, capacity as i16) as usize;
    (0..count)
        .map(|i| {
            let mut m = [0u32; 28];
            m.copy_from_slice(&words[i * 28..i * 28 + 28]);
            m
        })
        .collect()
}

/// `2960e0` (`esi` the word `[0x4e0350]`, `ebx` a pointer to `limit` words, written, stack 0 `limit`): the
/// objects of the scenario's AI points, one handle a word from the front of the block (none after the last);
/// `eax` is how many. `limit` is `0x7d0`, the block's words.
pub async fn find_runtime_environment_objects(cx: &mut AiCx<'_>, source: u32, limit: u32) -> (i32, Vec<u32>) {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Ebx), &vec![0; limit as usize]))];
    let ret = call_mem(cx, 0x2960e0, &[(Reg::Esi, source)], &[limit], &mut mem).await;
    (ret.eax as i32, mem[0].take().expect("the block comes back").words)
}

/// `1efb40` (`esi` a pointer to five words, written, stack 0 an object): whether the object has a frame to
/// describe (`al`); the words are what it found, which the callers do not read.
pub async fn collision_model_instance_new(cx: &mut AiCx<'_>, object: u32) -> bool {
    let mut mem = [Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 5]))];
    call_mem(cx, 0x1efb40, &[], &[object], &mut mem).await.eax as u8 != 0
}

/// A frame of an object: its `0x34` bytes as the words a matrix callee reads (the scale, the nine of the
/// rotation, the translation).
pub type Frame = [u32; 13];

/// `142570` (`eax` a pointer to three floats, `edx` a pointer to three floats, written, stack 0 a pointer to the
/// frame): the vector carried by the frame.
pub async fn matrix4x3_transform_point(cx: &mut AiCx<'_>, v: [f32; 3], frame: &Frame) -> [f32; 3] {
    let mut mem = [
        vec3(Slot::Reg(Reg::Eax), v),
        vec3(Slot::Reg(Reg::Edx), [0.0; 3]),
        Some(Mem::new(Slot::Stack(0), frame)),
    ];
    call_mem(cx, 0x142570, &[], &[0], &mut mem).await;
    mem[1].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `142640` (`eax` a pointer to three floats, `ecx` a pointer to the frame, `edx` a pointer to three floats,
/// written): the vector carried by the frame, as `142570` with the frame in a register.
pub async fn matrix4x3_transform_vector(cx: &mut AiCx<'_>, v: [f32; 3], frame: &Frame) -> [f32; 3] {
    let mut mem = [
        vec3(Slot::Reg(Reg::Eax), v),
        Some(Mem::new(Slot::Reg(Reg::Ecx), frame)),
        vec3(Slot::Reg(Reg::Edx), [0.0; 3]),
    ];
    call_mem(cx, 0x142640, &[], &[], &mut mem).await;
    mem[2].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `142700` (`esi` a pointer to three floats, `ecx` a pointer to the frame, `edx` a pointer to three floats,
/// written): the point as the frame sees it (the translation taken off, then the frame undone).
pub async fn matrix4x3_inverse_transform_point(cx: &mut AiCx<'_>, v: [f32; 3], frame: &Frame) -> [f32; 3] {
    let mut mem = [
        vec3(Slot::Reg(Reg::Esi), v),
        Some(Mem::new(Slot::Reg(Reg::Ecx), frame)),
        vec3(Slot::Reg(Reg::Edx), [0.0; 3]),
    ];
    call_mem(cx, 0x142700, &[], &[], &mut mem).await;
    mem[2].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `1427f0` (`eax` a pointer to three floats, `ecx` a pointer to the frame, `edx` a pointer to three floats,
/// written): the direction as the frame sees it (the frame undone, no translation).
pub async fn matrix4x3_inverse_transform_vector(cx: &mut AiCx<'_>, v: [f32; 3], frame: &Frame) -> [f32; 3] {
    let mut mem = [
        vec3(Slot::Reg(Reg::Eax), v),
        Some(Mem::new(Slot::Reg(Reg::Ecx), frame)),
        vec3(Slot::Reg(Reg::Edx), [0.0; 3]),
    ];
    call_mem(cx, 0x1427f0, &[], &[], &mut mem).await;
    mem[2].as_ref().expect("the block comes back").to_floats::<3>()
}

/// `bba80` (`eax` an object): whether a player can see the unit (`al`).
pub async fn object_visible_to_any_player(cx: &mut AiCx<'_>, object: u32) -> bool {
    call(cx, 0xbba80, &[(Reg::Eax, object)], &[]).await.eax as u8 != 0
}

/// `baeb0` (stack 0 a pointer to the four-word object iterator, read and written): steps to the next object of the
/// iterator's type mask (word 0); whether there is one (`eax` is its body, and word 2 the handle it stops at).
pub async fn object_iterator_next(cx: &mut AiCx<'_>, iterator: &mut [u32; 4]) -> bool {
    let mut mem = [Some(Mem::new(Slot::Stack(0), &*iterator)), None];
    let ret = call_mem(cx, 0xbaeb0, &[], &[0], &mut mem).await;
    iterator.copy_from_slice(&mem[0].as_ref().expect("the block comes back").words[..4]);
    ret.eax != 0
}
