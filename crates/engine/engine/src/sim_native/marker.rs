//! `b8d30`: a marker lookup, whole in Rust (docs/engine/engine/markers.md). The
//! parent resolver `b8ca0` and its attached test `10cf50` are read-only
//! and run here; the scan and transform fill are the kernel in
//! `sim_anim::markers`; the count test, the root-marker fill and the
//! epilogue from `b8ded` run here too. No guest body of the family runs,
//! and the entry returns to its caller, never into its own text.
use super::*;
use crate::function_eval::constant::ONE;
use guest_layout::points::{OBJECTS, TAG_ENTRIES};
use sim_tags::generated::layout::{Hlmt, Obje};

/// No guest function is called: the lookup answers every call itself.
pub const GUEST_CALLS: &[u32] = &[];

/// The parent chain's length bound. A cycle loops forever in retail; here
/// it panics by name.
const CHAIN: u32 = 4096;
/// The immediate of `mov eax, imm` at `b8db7`: `floor(2^36 / 0x34) + 1`,
/// the reciprocal the compiler divides the matrix bytes by `sizeof(matrix)`
/// with. A constant, so no read of the image's text.
const DIVISOR_RECIPROCAL: u32 = ((1u64 << 36) / 0x34 + 1) as u32;
/// The capacity argument, `[esp + 28]` once the frame is built.
const ROOT_CAPACITY_SLOT: u32 = 28;

/// `10cf50`: body `+0x12c` bit 0 set and bit 1 clear.
fn attached(g: &impl Memory, objects: u32, handle: u32) -> std::result::Result<bool, GuestFault> {
    let slots = g.u32(at(objects, 0x44))?;
    let body = g.u32(at(slots, object_slot(handle) + 8))?;
    let flags = g.u8(at(body, 0x12c))?;
    Ok(flags & 1 != 0 && flags >> 1 & 1 == 0)
}

/// `b8ca0`: the object whose model holds the markers. A child whose
/// definition inherits (definition `+2` bit 4) hands the lookup to its
/// parent (body `+0x14`); an attached object (body `+4` bit 0, kind byte
/// `+0xaa` of 2 to 4, `10cf50`) to the object at `+0x154`. The resolver
/// tail-calls itself after replacing its argument; here that is the loop.
fn owner(g: &impl Memory, mut handle: u32) -> std::result::Result<u32, GuestFault> {
    let objects = g.u32(OBJECTS.base)?;
    let tags = g.u32(TAG_ENTRIES.base)?;
    for _ in 0..CHAIN {
        let slots = g.u32(at(objects, 0x44))?;
        let body = g.u32(at(slots, object_slot(handle) + 8))?;
        let parent = g.u32(at(body, 20))?;
        if parent != u32::MAX {
            let definition = tag_view::<Obje>(g, tags, g.u32(body)?)?;
            if g.u8(definition.addr_of(Obje::FLAGS))? & (1 << 4) != 0 {
                handle = parent;
                continue;
            }
        }
        if g.u8(at(body, 4))? & 1 != 0 {
            let kind = g.u8(at(body, 0xaa))?;
            if (1u32.wrapping_shl(u32::from(kind)) as u8) & 0x1c != 0 && attached(g, objects, handle)? {
                return g.u32(at(body, 0x154));
            }
        }
        return Ok(handle);
    }
    unimplemented!("anim marker: parent chain deeper than {CHAIN}")
}

/// Both marker entry points resolve the same object and model handle.
/// The transform call reads node offsets before dereferencing the handle.
struct MarkerSource {
    body: u32,
    tags: u32,
    model: u32,
}

fn marker_source(g: &impl Memory, handle: u32) -> std::result::Result<Option<MarkerSource>, GuestFault> {
    if handle == u32::MAX {
        return Ok(None);
    }
    let objects = g.u32(OBJECTS.base)?;
    let slots = g.u32(at(objects, 0x44))?;
    let body = g.u32(at(slots, object_slot(handle) + 8))?;
    let tags = g.u32(TAG_ENTRIES.base)?;
    let definition = tag_view::<Obje>(g, tags, g.u32(body)?)?;
    let model = g.u32(definition.addr_of(Obje::MODEL))?;
    Ok((model != u32::MAX).then_some(MarkerSource { body, tags, model }))
}

/// The epilogue `b8ecc` with the count in `bp`: restore the saved
/// registers, `ax` the count, `ret 12`.
fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.eax = (c.eax & 0xffff_0000) | (c.ebp & 0xffff);
    c.ebp = pop(c, g)?;
    add_flags(c, c.esp, 8);
    c.esp = at(c.esp, 8);
    ret(g, c, 12)
}

/// `b8df8`: no marker was found, so the answer is the object's own root
/// frame at `ebx`: identity matrices, then the object's node matrix
/// (negated on the left column when the object is mirrored). The object is
/// the entry's argument, not the resolved owner.
fn root(c: &mut CpuAbi, g: &mut impl Memory, sp: u32) -> Result {
    c.esi = g.u32(at(sp, 24))?;
    let objects = g.u32(OBJECTS.base)?;
    let slots = g.u32(at(objects, 0x44))?;
    let one = g.u32(ONE)?;
    let slot = object_slot(c.esi);
    let obj = g.u32(at(slots, slot + 8))?;
    put_xmm(c, 0, [0; 4]);
    put_xmm(c, 1, scalar(one));
    g.set_u16(c.ebx, 0)?;
    for i in 0..13 {
        g.set_u32(
            at(c.ebx, 4 + 4 * i),
            if matches!(i, 0 | 1 | 5 | 9) { one } else { 0 },
        )?;
    }
    let slots = g.u32(at(objects, 0x44))?;
    let current = g.u32(at(slots, slot + 8))?;
    let mut src = at(current, g.u16(at(current, 0x116))? as i16 as u32);
    let mut dst = at(c.ebx, 56);
    let step = if c.eflags & (1 << 10) == 0 {
        4
    } else {
        u32::MAX - 3
    };
    for _ in 0..13 {
        g.set_u32(dst, g.u32(src)?)?;
        src = at(src, step);
        dst = at(dst, step);
    }
    g.set_u32(at(c.ebx, 108), 0)?;
    c.edx = g.u32(at(obj, 4))? >> 10;
    if c.edx & 1 != 0 {
        for (i, offset) in [(1, 72), (1, 76), (0, 80)] {
            let v = op(c, Sub, 0, g.u32(at(c.ebx, offset))?);
            put_xmm(c, i, scalar(v));
            g.set_u32(at(c.ebx, offset), v)?;
        }
    }
    c.eax = g.u32(at(sp, ROOT_CAPACITY_SLOT))?;
    c.eax = if c.eax == 0 { 1 } else { c.eax & 0xffff_0000 };
    c.ecx = 0;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    add_flags(c, c.esp, 8);
    c.esp = at(c.esp, 8);
    ret(g, c, 12)
}

/// `1d8f00` (`ecx` the render model's tag handle, `edi` the group name):
/// `eax` the index of the first group of that name, or `-1`. A `-1` handle
/// or name, a zero name, no groups or no match all answer `-1`. Preserves
/// `esi`; `ecx`, `edx` and the flags are scratch no caller reads.
pub fn group(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = crate::sim_anim::markers::scan(g, c.ecx, c.edi)?;
    c.eflags_defined &= !STATUS;
    ret(g, c, 0)
}

/// `1d90b0` (`esi` the model handle, `edi` the group name; stack, `[esp +
/// 4 + 4n]`: the node array `0`, the remap table `2`, the node matrices
/// `4`, the mirror byte `5`, the output `6`, the capacity `7`; `ret 0x20`):
/// the scan `1d8f00` then the fill `1d8f50` as one Rust call
/// (`engine::sim_anim::markers`), `eax` the count. Arguments `1` and `3`
/// are never read. A decline panics `anim marker: <reason>`.
pub fn fill(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let sp = c.esp;
    let call = crate::sim_anim::markers::Call {
        handle: c.esi,
        name: c.edi,
        nodes_at: g.u32(at(sp, 4))?,
        remap: g.u32(at(sp, 12))?,
        matrices_at: g.u32(at(sp, 20))?,
        mirror: g.u32(at(sp, 24))? as u8 != 0,
        out: g.u32(at(sp, 28))?,
        capacity: g.u32(at(sp, 32))? as i32,
    };
    if let Err(why) = crate::sim_anim::markers::fill_call(c, g, &call)? {
        unimplemented!("anim marker: {}", why.name());
    }
    c.eflags_defined &= !STATUS;
    ret(g, c, 0x20)
}

/// Select the model and its node matrices for a marker lookup. When the
/// model is absent, produce the object's root marker, including mirroring.
pub fn transforms(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    // The lookups an effect's creation makes (`sim_anim::markers::seen`).
    use crate::sim_anim::markers::seen;
    let call = g.u32(c.esp).ok().filter(|r| seen::EFFECT_LOCATIONS.contains(r)).map(|caller| {
        let word = |n: u32| g.u32(at(c.esp, n)).unwrap_or(0);
        (caller, word(4), word(8), word(12) as i32, c.ebx, c.ebp)
    });
    let transfer = transforms_inner(c, g)?;
    if let Some((caller, object, name, capacity, out, effect)) = call {
        let count = u32::from(c.eax as u16);
        seen::record(seen::Seen {
            kind: seen::Kind::Object,
            caller,
            effect,
            object,
            name,
            capacity,
            count,
            node: if count > 0 { g.u16(out).ok() } else { None },
            raw_node: None,
            remap: 0,
            remap_entry: None,
            remap_head: Vec::new(),
        });
    }
    Ok(transfer)
}

fn transforms_inner(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.esp = c.esp.wrapping_sub(8);
    for saved in [c.ebp, c.esi] {
        push(c, g, saved)?;
    }
    c.esi = g.u32(at(c.esp, 20))?;
    c.ebp = 0;
    test_byte(c, c.ecx as u8);
    let saved = c.edi;
    push(c, g, saved)?;
    c.eax = c.esi;
    if c.ecx as u8 == 0 {
        c.eax = owner(g, c.esi)?;
    }
    let sp = c.esp;
    let Some(MarkerSource { body: obj, tags, model }) = marker_source(g, c.eax)? else {
        return root(c, g, sp);
    };
    c.esi = at(obj, g.u16(at(obj, 0x11a))? as i16 as u32);
    c.ebp = at(obj, g.u16(at(obj, 0x116))? as i16 as u32);
    let model = tag_view::<Hlmt>(g, tags, model)?;
    let bytes = g.u16(at(obj, 0x114))? as i16 as u32;
    g.set_u8(at(sp, 12), ((g.u32(at(obj, 4))? >> 10) & 1) as u8)?;
    // The compiler divides the byte count by sizeof(matrix).
    // EAX retains the low half of the widening multiply on entry
    // to the lookup.
    let wide = u64::from(bytes) * u64::from(DIVISOR_RECIPROCAL);
    c.eax = wide as u32;
    c.ecx = g.u32(model.addr_of(Hlmt::RENDER_MODEL))?;
    c.edi = g.u32(at(sp, 28))?;
    let high = (wide >> 32) as u32;
    c.edx = high >> 4;
    let carry = (high >> 3) & 1;
    flags(c, szp(c.edx) | carry, STATUS & !(0x800 | 0x10));
    g.set_u32(at(sp, 16), c.edx)?;
    g.set_u32(at(sp, 16), c.ecx)?;
    // The scan `1d8f00` and the transform fill `1d8f50` as one
    // Rust call (engine::sim_anim::markers); a decline panics.
    let count = crate::sim_anim::markers::run(c, g)?;
    // `b8ded`: `mov ebp, eax; test bp, bp; jne b8ecc`.
    c.ebp = count;
    logic_flags(c, count & 0xffff);
    if count as u16 != 0 {
        return leave(c, g);
    }
    root(c, g, sp)
}

/// `b8d30(ebx: out, cl 0; object, name, capacity)` for a Rust caller that holds the memory the
/// call reads and writes (the AI's marker lookups, docs/engine/engine/markers.md): the port
/// [`transforms`] itself, entered with the registers and the three stack words of a call whose
/// frame is at `stack` (the return address, then the arguments; at least 32 bytes below it and
/// 16 above it are written), so the records written at `out`, the answer and every decline are
/// the guest call's. `mxcsr` is the MXCSR the call runs under. The answer is `eax` whole.
pub fn lookup(
    g: &mut impl Memory,
    mxcsr: u32,
    stack: u32,
    object: u32,
    name: u32,
    capacity: u32,
    out: u32,
) -> std::result::Result<u32, GuestFault> {
    let mut c = CpuAbi { esp: stack, ebx: out, ecx: 0, mxcsr, ..CpuAbi::default() };
    for (i, word) in [0, object, name, capacity].into_iter().enumerate() {
        g.set_u32(at(stack, 4 * i as u32), word)?;
    }
    transforms(&mut c, g)?;
    Ok(c.eax)
}

/// `b8d30(object, name, capacity 1)` with `cl` clear, for a Rust caller:
/// the world position (three binary32 bit patterns, the record's
/// `+0x60`) of the first marker `name` of `object`, or of its root frame
/// when it has none (`b8df8`: the object's node 0 matrix, `+0x28` of the
/// matrix block at body `+0x116`). It is [`transforms`]'s selection and
/// the same kernel; the record is returned, not written. A decline of
/// the kernel is the caller's to name.
pub fn world_position(
    g: &impl Memory,
    mxcsr: u32,
    object: u32,
    name: u32,
) -> std::result::Result<std::result::Result<[u32; 3], crate::sim_anim::markers::Decline>, GuestFault> {
    if let Some(MarkerSource { body: obj, tags, model }) = marker_source(g, owner(g, object)?)? {
        let model = tag_view::<Hlmt>(g, tags, model)?;
        let call = crate::sim_anim::markers::Call {
            handle: g.u32(model.addr_of(Hlmt::RENDER_MODEL))?,
            name,
            nodes_at: at(obj, g.u16(at(obj, 0x11a))? as i16 as u32),
            matrices_at: at(obj, g.u16(at(obj, 0x116))? as i16 as u32),
            // The output is never written; zero keeps clear of every read.
            out: 0,
            mirror: (g.u32(at(obj, 4))? >> 10) & 1 != 0,
            capacity: 1,
            remap: 0,
        };
        match crate::sim_anim::markers::records(mxcsr, &call, g) {
            Ok(records) => {
                if let Some(first) = records.first() {
                    return Ok(Ok(first.world.position.0));
                }
            }
            Err(why) => return Ok(Err(why)),
        }
    }
    // `b8df8`: the root frame of the object itself.
    let objects = g.u32(OBJECTS.base)?;
    let slots = g.u32(at(objects, 0x44))?;
    let current = g.u32(at(slots, object_slot(object) + 8))?;
    let src = at(current, g.u16(at(current, 0x116))? as i16 as u32);
    Ok(Ok([g.u32(at(src, 0x28))?, g.u32(at(src, 0x2c))?, g.u32(at(src, 0x30))?]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::Guest;
    use runtime::guest::Permissions;

    const HEADER: u32 = 0x0050_0000;
    const SLOTS: u32 = 0x0050_1000;
    const TAGS: u32 = 0x0061_0000;
    const DEF: u32 = 0x0061_1000;
    const CHILD: u32 = 0x0060_0000;
    const PARENT: u32 = 0x0060_1000;
    const ATTACHED: u32 = 0x0060_2000;
    const CHILD_HANDLE: u32 = 4;
    const PARENT_HANDLE: u32 = 5;
    const ATTACHED_HANDLE: u32 = 6;
    const RAM_END: u32 = 0x0080_0000;
    const FRAME: u32 = 0x007f_0000;
    const OUT: u32 = 0x007e_0000;
    const EYE: u32 = 0x0400_0095;
    const MXCSR: u32 = 0x1f80;

    fn world() -> Guest {
        let mut g = Guest::new();
        g.map_zeroed(0, RAM_END, Permissions::RW).unwrap();
        let word = |g: &mut Guest, a: u32, v: u32| g.set_u32(a, v).unwrap();
        word(&mut g, OBJECTS.base, HEADER);
        word(&mut g, HEADER + 0x44, SLOTS);
        word(&mut g, TAG_ENTRIES.base, TAGS);
        word(&mut g, TAGS + 16 + 8, DEF);
        for (handle, body) in [(CHILD_HANDLE, CHILD), (PARENT_HANDLE, PARENT), (ATTACHED_HANDLE, ATTACHED)] {
            word(&mut g, SLOTS + 12 * handle + 8, body);
            word(&mut g, body, 1);
            word(&mut g, body + 0x14, u32::MAX);
        }
        g
    }

    /// `b8ca0`: a child whose definition inherits hands the lookup to its
    /// parent; one whose definition does not answers itself.
    #[test]
    fn an_inheriting_child_resolves_to_its_parent() {
        let mut g = world();
        g.set_u32(CHILD + 0x14, PARENT_HANDLE).unwrap();
        g.set_u8(DEF + 2, 0x10).unwrap();
        assert_eq!(owner(&g, CHILD_HANDLE).unwrap(), PARENT_HANDLE);
        g.set_u8(DEF + 2, 0).unwrap();
        assert_eq!(owner(&g, CHILD_HANDLE).unwrap(), CHILD_HANDLE);
    }

    /// `b8ca0` with `10cf50`: an attached object (body `+4` bit 0, kind 2
    /// to 4) whose `+0x12c` has bit 0 set and bit 1 clear hands the lookup
    /// to the object at `+0x154`; no other flags do.
    #[test]
    fn an_attached_object_resolves_to_its_host() {
        let mut g = world();
        g.set_u32(ATTACHED + 4, 1).unwrap();
        g.set_u8(ATTACHED + 0xaa, 3).unwrap();
        g.set_u32(ATTACHED + 0x154, CHILD_HANDLE).unwrap();
        for (flags, answer) in [(1, CHILD_HANDLE), (3, ATTACHED_HANDLE), (0, ATTACHED_HANDLE), (2, ATTACHED_HANDLE)] {
            g.set_u8(ATTACHED + 0x12c, flags).unwrap();
            assert_eq!(owner(&g, ATTACHED_HANDLE).unwrap(), answer, "flags {flags}");
        }
        // A kind outside 2 to 4 is never attached.
        g.set_u8(ATTACHED + 0x12c, 1).unwrap();
        g.set_u8(ATTACHED + 0xaa, 5).unwrap();
        assert_eq!(owner(&g, ATTACHED_HANDLE).unwrap(), ATTACHED_HANDLE);
    }

    #[test]
    fn a_missing_inherited_model_uses_the_childs_root_in_both_lookups() {
        let mut g = world();
        g.set_u32(CHILD + 0x14, PARENT_HANDLE).unwrap();
        g.set_u8(DEF + 2, 0x10).unwrap();
        // Only the parent has no model. Following the child's model or
        // using the absent model as a slot would fault.
        let parent_def = DEF + 0x1000;
        g.set_u32(PARENT, 2).unwrap();
        g.set_u32(TAGS + 2 * 16 + 8, parent_def).unwrap();
        g.set_u32(parent_def + 0x38, u32::MAX).unwrap();
        g.set_u32(DEF + 0x38, 3).unwrap();
        for slot in [3, 0xffff] {
            g.set_u32(TAGS + slot * 16 + 8, RAM_END).unwrap();
        }
        g.set_u32(ONE, 1.0f32.to_bits()).unwrap();
        g.set_u16(CHILD + 0x116, 0x200).unwrap();
        let position = [1.5f32, -2.0, 3.25].map(f32::to_bits);
        for (i, word) in position.into_iter().enumerate() {
            g.set_u32(CHILD + 0x200 + 0x28 + 4 * i as u32, word).unwrap();
        }
        assert_eq!(world_position(&g, MXCSR, CHILD_HANDLE, EYE).unwrap().unwrap(), position);
        lookup(&mut g, MXCSR, FRAME, CHILD_HANDLE, EYE, 1, OUT).unwrap();
        assert_eq!([0x60, 0x64, 0x68].map(|at| g.u32(OUT + at).unwrap()), position);
    }

    #[test]
    fn both_lookups_fault_on_the_render_model_word_of_a_truncated_model() {
        let mut g = world();
        // The salted handle's unsigned slot points at the last mapped word.
        g.set_u32(DEF + 0x38, 0xe300_fffe).unwrap();
        g.set_u32(TAGS + 0xfffe * 16 + 8, RAM_END - 4).unwrap();
        let fault = world_position(&g, MXCSR, CHILD_HANDLE, EYE).unwrap_err();
        assert_eq!((fault.addr, fault.len), (RAM_END, 4));
        assert_eq!(lookup(&mut g, MXCSR, FRAME, CHILD_HANDLE, EYE, 1, OUT).unwrap_err(), fault);
    }

    /// A parent cycle loops forever in retail; here it panics by name.
    #[test]
    #[should_panic(expected = "anim marker: parent chain deeper than")]
    fn a_parent_cycle_panics_by_name() {
        let mut g = world();
        g.set_u32(CHILD + 0x14, CHILD_HANDLE).unwrap();
        g.set_u8(DEF + 2, 0x10).unwrap();
        let _ = owner(&g, CHILD_HANDLE);
    }
}
