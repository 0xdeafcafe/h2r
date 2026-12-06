//! `0x00212380`: build a game variant from its type's template. ECX is the
//! variant type, `[ebp + 0xc]` (the second stack argument) the variant's
//! name; the first stack argument is unused (`ret 8`); EAX is the slot the
//! type lookup `0x215c00` returned, `-1` when it declines
//! (`guest_layout::points::VARIANT_TEMPLATE`).
//!
//! The function zeroes a `0x130`-byte record on its frame, jumps on the
//! type through a table to one of seven templates (types 1, 2, 5, 6, 9, 10
//! and 11; the table's other slots are null and retail jumps to zero for
//! them), fills the type's fields, copies the record, saves it through
//! `0x212ec0` and discards the slot when the save fails.
//!
//! Each template is a pair of segments around its two guest calls (the
//! scenario's localisation lookup `0x1a0180`, then the CRT string copy
//! `0x3207ed`); the shared tail has four more. The body replays retail
//! register and stack effect for effect, each call a call transfer resumed
//! at the retail site after it. EFLAGS: only the exits' flag producers
//! matter (the `cmp` after the type lookup, the `test al, al` after the
//! save, and the discard call's own flags), so the templates' intermediate
//! flags are not replayed.
use crate::glue::{Memory, Result, call, pop, push, ret, sub_flags};
use crate::replay::test8;
use runtime::{CpuAbi, GuestFault};

type Fault<T> = std::result::Result<T, GuestFault>;

/// The type lookup: `(type, name)` pushed, EAX the slot or `-1`.
pub const LOOKUP: u32 = 0x0021_5c00;
/// The scenario localisation lookup; EDI the key, one stack argument.
pub const LOCALISE: u32 = 0x001a_0180;
/// The CRT string copy, cdecl `(dst, src, count)`.
pub const COPY: u32 = 0x0032_07ed;
/// The record's checksum fix, EBX the record.
pub const SEAL: u32 = 0x0019_d650;
/// The record save (`guest_layout::points::VARIANT_SAVE`).
pub const SAVE: u32 = 0x0021_2ec0;
/// The slot discard.
pub const DISCARD: u32 = 0x0021_5e60;

/// The game's scenario global: `+0x16c` names the tag whose `+0x1c` word
/// gates the localisation lookup.
const SCENARIO: u32 = 0x004e_034c;
const TAG_DATA: u32 = 0x004e_3b44;

/// One template: its entry, the join after the localisation call, the
/// resume after the string copy, the lookup key and which registers the
/// tag walk uses.
struct Template {
    /// Where the template starts in the XBE; it names the row.
    #[allow(dead_code)]
    entry: u32,
    join: u32,
    copied: u32,
    key: u32,
    /// The tag walk leaves the table in ECX and the entry in EDX; the
    /// other form only loads EDX with the table.
    tag_in_ecx: bool,
}

const TEMPLATES: [Template; 7] = [
    Template { entry: 0x0021_23b0, join: 0x0021_240a, copied: 0x0021_241e, key: 0x0e00_0780, tag_in_ecx: true },
    Template { entry: 0x0021_2494, join: 0x0021_24ee, copied: 0x0021_2502, key: 0x0c00_0782, tag_in_ecx: true },
    Template { entry: 0x0021_2578, join: 0x0021_25d2, copied: 0x0021_25e6, key: 0x0f00_0781, tag_in_ecx: true },
    Template { entry: 0x0021_2674, join: 0x0021_26ce, copied: 0x0021_26e2, key: 0x1200_0783, tag_in_ecx: true },
    Template { entry: 0x0021_2765, join: 0x0021_27bf, copied: 0x0021_27d3, key: 0x0b00_077f, tag_in_ecx: false },
    Template { entry: 0x0021_2886, join: 0x0021_28e0, copied: 0x0021_28f4, key: 0x0f00_0785, tag_in_ecx: true },
    Template { entry: 0x0021_29a3, join: 0x0021_29fd, copied: 0x0021_2a11, key: 0x1300_0784, tag_in_ecx: true },
];

/// The jump table at `0x212b90` by `type - 1`: an index into
/// [`TEMPLATES`], `None` for the null slots.
const TABLE: [Option<usize>; 11] = [
    Some(0),
    Some(1),
    None,
    None,
    Some(2),
    Some(3),
    None,
    None,
    Some(4),
    Some(5),
    Some(6),
];

const AFTER_LOOKUP: u32 = 0x0021_239b;
const AFTER_SEAL: u32 = 0x0021_2b40;
const AFTER_TAIL_COPY: u32 = 0x0021_2b53;
const AFTER_SAVE: u32 = 0x0021_2b6c;
const AFTER_DISCARD: u32 = 0x0021_2b7a;

/// The retail PC after each call the port makes.
pub const SITES: &[u32] = &[
    AFTER_LOOKUP,
    0x0021_240a,
    0x0021_241e,
    0x0021_24ee,
    0x0021_2502,
    0x0021_25d2,
    0x0021_25e6,
    0x0021_26ce,
    0x0021_26e2,
    0x0021_27bf,
    0x0021_27d3,
    0x0021_28e0,
    0x0021_28f4,
    0x0021_29fd,
    0x0021_2a11,
    AFTER_SEAL,
    AFTER_TAIL_COPY,
    AFTER_SAVE,
    AFTER_DISCARD,
];

fn sp(c: &CpuAbi, k: u32) -> u32 {
    c.esp.wrapping_add(k)
}

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

/// `rep stosd` of zero over the record at `EDI`, ECX dwords.
fn rep_stosd(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
    assert!(c.eflags & 0x400 == 0, "collision: variant template: DF set");
    while c.ecx != 0 {
        g.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(4);
        c.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd` from `ESI` to `EDI`, ECX dwords.
fn rep_movsd(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
    assert!(c.eflags & 0x400 == 0, "collision: variant template: DF set");
    while c.ecx != 0 {
        let v = g.u32(c.esi)?;
        g.set_u32(c.edi, v)?;
        c.esi = c.esi.wrapping_add(4);
        c.edi = c.edi.wrapping_add(4);
        c.ecx -= 1;
    }
    Ok(())
}

/// The function, from its entry or from a resume site after one of its
/// calls. Registers and stack are the guest's at that PC.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    if pc == guest_layout::points::VARIANT_TEMPLATE.base {
        return entry(c, g);
    }
    match pc {
        AFTER_LOOKUP => return after_lookup(c, g),
        AFTER_SEAL => return after_seal(c, g),
        AFTER_TAIL_COPY => return after_tail_copy(c, g),
        AFTER_SAVE => return after_save(c, g),
        AFTER_DISCARD => {
            g.set_u32(sp(c, 0xc), u32::MAX)?;
            return exit(c, g);
        }
        _ => {}
    }
    for (n, t) in TEMPLATES.iter().enumerate() {
        if pc == t.join {
            return copy_name(c, g, n);
        }
        if pc == t.copied {
            return fill(c, g, n);
        }
    }
    unimplemented!("collision: variant template: entered at {pc:#x}")
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    push(c, g, c.ebp)?;
    c.ebp = c.esp;
    c.esp &= !7;
    c.esp = c.esp.wrapping_sub(0x464);
    c.eax = g.u32(at(c.ebp, 0xc))?;
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.esi = c.ecx;
    push(c, g, c.eax)?;
    push(c, g, c.esi)?;
    call(c, g, LOOKUP, AFTER_LOOKUP)
}

/// `0x21239b`: the lookup returned the slot in EAX.
fn after_lookup(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    sub_flags(c, c.eax, u32::MAX, 32);
    g.set_u32(sp(c, 0xc), c.eax)?;
    if c.eax == u32::MAX {
        return exit(c, g);
    }
    c.esi = c.esi.wrapping_sub(1);
    let Some(Some(n)) = TABLE.get(c.esi as usize).copied() else {
        unimplemented!(
            "collision: variant template: type {} has no template (retail jumps through a null slot)",
            c.esi.wrapping_add(1)
        );
    };
    template(c, g, n)
}

/// A template's first half: clear the record, look the scenario's tag up
/// and ask for the localised string when there is one, then the copy.
fn template(c: &mut CpuAbi, g: &mut impl Memory, n: usize) -> Result {
    let t = &TEMPLATES[n];
    c.eax = 0;
    c.ecx = 0x4c;
    c.edi = sp(c, 0x10);
    rep_stosd(c, g)?;
    c.eax = g.u32(SCENARIO)?;
    c.ebx = 0;
    g.set_u16(sp(c, 0x270), 0)?;
    'ask: {
        if c.eax == 0 {
            break 'ask;
        }
        c.eax = g.u32(at(c.eax, 0x16c))?;
        if c.eax == u32::MAX {
            break 'ask;
        }
        if t.tag_in_ecx {
            c.ecx = g.u32(TAG_DATA)?;
            c.eax &= 0xffff;
            c.eax <<= 4;
            c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
            c.eax = g.u32(at(c.edx, 4))?;
        } else {
            c.edx = g.u32(TAG_DATA)?;
            c.eax &= 0xffff;
            c.eax <<= 4;
            c.eax = g.u32(at(at(c.eax, c.edx), 8))?;
            c.eax = g.u32(at(c.eax, 4))?;
        }
        c.eax = g.u32(at(c.eax, 0x1c))?;
        if c.eax == u32::MAX {
            break 'ask;
        }
        c.ecx = sp(c, 0x270);
        push(c, g, c.ecx)?;
        c.edi = t.key;
        return call(c, g, LOCALISE, t.join);
    }
    copy_name(c, g, n)
}

/// The join: `copy(&record, &name, 0x1f)` through the CRT, resumed at
/// the template's `copied` site.
fn copy_name(c: &mut CpuAbi, g: &mut impl Memory, n: usize) -> Result {
    push(c, g, 0x1f)?;
    c.edx = sp(c, 0x274);
    push(c, g, c.edx)?;
    c.eax = sp(c, 0x1c);
    push(c, g, c.eax)?;
    call(c, g, COPY, TEMPLATES[n].copied)
}

/// A template's second half: its fields into the record. `n` indexes
/// [`TEMPLATES`].
fn fill(c: &mut CpuAbi, g: &mut impl Memory, n: usize) -> Result {
    match n {
        0 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.edx = g.u32(sp(c, 0x10c))?;
            c.eax = (c.eax & 0xffff_8f9a) | 0xf9a;
            g.set_u32(sp(c, 0x64), c.eax)?;
            c.eax = 0x10;
            c.ecx = 2;
            c.edx &= 0xffff_fffa;
            c.esp = c.esp.wrapping_add(0xc);
            g.set_u32(sp(c, 0x84), c.eax)?;
            g.set_u32(sp(c, 0x88), c.eax)?;
            c.eax = 5;
            c.edx |= c.ecx;
            g.set_u32(sp(c, 0x54), c.ecx)?;
            g.set_u32(sp(c, 0x60), 0x19)?;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            g.set_u32(sp(c, 0xb8), c.ecx)?;
            g.set_u32(sp(c, 0xbc), 0xa)?;
            g.set_u32(sp(c, 0x100), c.edx)?;
            tail(c, g)
        }
        1 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.eax = (c.eax & 0xffff_8f9a) | 0xf9a;
            g.set_u32(sp(c, 0x64), c.eax)?;
            c.eax = 0x10;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            c.eax = 5;
            g.set_u32(sp(c, 0x9c), c.eax)?;
            g.set_u32(sp(c, 0xa0), c.eax)?;
            c.eax = g.u32(sp(c, 0x10c))?;
            c.esp = c.esp.wrapping_add(0xc);
            c.eax &= 0xffff_ffe0;
            g.set_u32(sp(c, 0x54), 4)?;
            g.set_u32(sp(c, 0x60), 0x78)?;
            g.set_u32(sp(c, 0xbc), 0xa)?;
            g.set_u32(sp(c, 0x100), c.eax)?;
            g.set_u16(sp(c, 0x104), 0x3c)?;
            tail_two(c, g)
        }
        2 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.eax = (c.eax & 0xffff_8f9a) | 0xf9a;
            g.set_u32(sp(c, 0x64), c.eax)?;
            c.eax = 0x10;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            c.eax = 5;
            g.set_u32(sp(c, 0x9c), c.eax)?;
            g.set_u32(sp(c, 0xa0), c.eax)?;
            c.eax = g.u32(sp(c, 0x10c))?;
            c.esp = c.esp.wrapping_add(0xc);
            c.eax &= 0xffff_fff8;
            g.set_u32(sp(c, 0x54), 3)?;
            g.set_u32(sp(c, 0x60), 0x78)?;
            g.set_u32(sp(c, 0xbc), 0xa)?;
            g.set_u32(sp(c, 0x100), c.eax)?;
            g.set_u16(sp(c, 0x104), 1)?;
            g.set_u16(sp(c, 0x106), c.ebx as u16)?;
            g.set_u16(sp(c, 0x108), c.ebx as u16)?;
            g.set_u16(sp(c, 0x10a), c.ebx as u16)?;
            tail_two(c, g)
        }
        3 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.eax = (c.eax & 0xffff_8f9a) | 0xf9a;
            c.ecx = 2;
            g.set_u32(sp(c, 0xc4), c.ecx)?;
            g.set_u16(sp(c, 0x110), c.ecx as u16)?;
            c.ecx = g.u32(sp(c, 0x10c))?;
            g.set_u32(sp(c, 0x64), c.eax)?;
            c.eax = 0x10;
            c.ecx &= 0xffff_ffdb;
            c.esp = c.esp.wrapping_add(0xc);
            g.set_u32(sp(c, 0x84), c.eax)?;
            g.set_u32(sp(c, 0x88), c.eax)?;
            c.eax = 5;
            c.ecx |= 0x1b;
            g.set_u32(sp(c, 0x54), 7)?;
            g.set_u32(sp(c, 0x60), 0xf)?;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            g.set_u32(sp(c, 0xbc), 0xa)?;
            g.set_u32(sp(c, 0x100), c.ecx)?;
            tail(c, g)
        }
        4 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.edx = g.u32(sp(c, 0x10c))?;
            c.eax = ((c.eax | 1) & 0xffff_8f9b) | 0xf9a;
            g.set_u32(sp(c, 0x64), c.eax)?;
            c.eax = 0x10;
            c.ecx = 2;
            c.edx &= 0xffff_ff03;
            c.esp = c.esp.wrapping_add(0xc);
            g.set_u32(sp(c, 0x84), c.eax)?;
            g.set_u32(sp(c, 0x88), c.eax)?;
            c.eax = 0xa;
            c.edx |= c.ecx;
            g.set_u32(sp(c, 0x54), 1)?;
            g.set_u32(sp(c, 0x60), 3)?;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            g.set_u32(sp(c, 0xb8), c.ecx)?;
            g.set_u32(sp(c, 0xbc), c.eax)?;
            g.set_u32(sp(c, 0x100), c.edx)?;
            g.set_u32(sp(c, 0x10c), c.ebx)?;
            g.set_u16(sp(c, 0x118), c.ebx as u16)?;
            g.set_u16(sp(c, 0x11a), c.ebx as u16)?;
            g.set_u32(sp(c, 0x104), 0x1e)?;
            g.set_u32(sp(c, 0x108), c.ebx)?;
            g.set_u32(sp(c, 0x114), c.ebx)?;
            g.set_u32(sp(c, 0x110), c.ebx)?;
            tail(c, g)
        }
        5 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.edx = g.u32(sp(c, 0x10c))?;
            c.eax = ((c.eax | 1) & 0xffff_8f9b) | 0xf9a;
            g.set_u32(sp(c, 0x64), c.eax)?;
            c.eax = 0x10;
            c.edx &= 0xffff_ff23;
            c.esp = c.esp.wrapping_add(0xc);
            c.ecx = 3;
            g.set_u32(sp(c, 0x84), c.eax)?;
            g.set_u32(sp(c, 0x88), c.eax)?;
            c.eax = 0xa;
            c.edx |= 0x22;
            g.set_u32(sp(c, 0x54), 9)?;
            g.set_u32(sp(c, 0x60), c.ecx)?;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            g.set_u32(sp(c, 0xbc), c.eax)?;
            g.set_u32(sp(c, 0x100), c.edx)?;
            g.set_u32(sp(c, 0x10c), c.ebx)?;
            g.set_u16(sp(c, 0x118), 5)?;
            g.set_u16(sp(c, 0x11a), c.ecx as u16)?;
            g.set_u32(sp(c, 0x104), 0x1e)?;
            g.set_u32(sp(c, 0x108), c.ebx)?;
            g.set_u32(sp(c, 0x114), c.ebx)?;
            g.set_u32(sp(c, 0x110), 1)?;
            tail_two(c, g)
        }
        6 => {
            c.eax = g.u32(sp(c, 0x64))?;
            c.eax = ((c.eax | 1) & 0xffff_8f9b) | 0xf9a;
            c.esp = c.esp.wrapping_add(0xc);
            g.set_u32(sp(c, 0x58), c.eax)?;
            c.eax = 0x10;
            g.set_u32(sp(c, 0x84), c.eax)?;
            g.set_u32(sp(c, 0x88), c.eax)?;
            c.eax = 0xa;
            g.set_u32(sp(c, 0x90), c.eax)?;
            g.set_u32(sp(c, 0x94), c.eax)?;
            g.set_u32(sp(c, 0xbc), c.eax)?;
            c.eax = 5;
            g.set_u32(sp(c, 0x54), 8)?;
            g.set_u32(sp(c, 0x60), 0x12c)?;
            g.set_u16(sp(c, 0x104), c.eax as u16)?;
            g.set_u16(sp(c, 0x100), 3)?;
            g.set_u16(sp(c, 0x102), c.eax as u16)?;
            tail_two(c, g)
        }
        _ => unreachable!("collision: variant template: template {n}"),
    }
}

/// `0x212a85`: the second form's extra word, then the shared tail.
fn tail_two(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    g.set_u32(sp(c, 0xb8), 2)?;
    tail(c, g)
}

/// `0x212a90`: finish the record, copy it, seal it and copy the name in.
fn tail(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    g.set_u16(sp(c, 0x52), c.ebx as u16)?;
    for k in [0x5c, 0x68, 0x8c, 0x98, 0xb4] {
        g.set_u32(sp(c, k), c.ebx)?;
    }
    c.esi = sp(c, 0x10);
    c.edi = sp(c, 0x140);
    c.ecx = 0x4c;
    g.set_u32(sp(c, 0xc0), c.ebx)?;
    for k in 0xdc..=0xe7 {
        g.set_u8(sp(c, k), c.ebx as u8)?;
    }
    g.set_u8(sp(c, 0x13), 0xff)?;
    g.set_u32(sp(c, 0x64), 0x1e0)?;
    rep_movsd(c, g)?;
    let b = g.u8(sp(c, 0x140))? & 0xfe;
    g.set_u8(sp(c, 0x140), b)?;
    c.ebx = sp(c, 0x140);
    call(c, g, SEAL, AFTER_SEAL)
}

/// `0x212b40`: the record sealed; copy the name into it.
fn after_seal(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.ecx = g.u32(at(c.ebp, 0xc))?;
    push(c, g, 0x1f)?;
    push(c, g, c.ecx)?;
    c.edx = sp(c, 0x14c);
    push(c, g, c.edx)?;
    call(c, g, COPY, AFTER_TAIL_COPY)
}

/// `0x212b53`: save the record under the slot.
fn after_tail_copy(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(sp(c, 0x18))?;
    c.esp = c.esp.wrapping_add(0xc);
    push(c, g, c.eax)?;
    c.eax = c.ebx;
    g.set_u16(sp(c, 0x186), 0)?;
    call(c, g, SAVE, AFTER_SAVE)
}

/// `0x212b6c`: a failed save discards the slot.
fn after_save(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    test8(c, c.eax as u8);
    if c.eax & 0xff != 0 {
        return exit(c, g);
    }
    c.ecx = g.u32(sp(c, 0xc))?;
    push(c, g, c.ecx)?;
    call(c, g, DISCARD, AFTER_DISCARD)
}

/// `0x212b82`: the slot in EAX and the frame.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(sp(c, 0xc))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = c.ebp;
    c.ebp = pop(c, g)?;
    ret(g, c, 8)
}
