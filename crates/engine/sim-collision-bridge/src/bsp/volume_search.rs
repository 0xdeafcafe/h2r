//! `0x1dde10`: the collision BSP's volume search (docs/engine/sim-collision/collision-queries.md,
//! "Volume search"). EAX the BSP, CX the breakable count, EDX the
//! breakable mask, ESI the result; stack: the centre and the radius
//! (`ret 8`). EAX is 1 when the result lists a surface, edge or vertex.
//!
//! The body builds the search context in its `0x228`-byte frame (`+0` BSP,
//! `+4` count, `+8` mask, `+0xc` centre, `+0x10` radius, `+0x14` result,
//! `+0x18` recorded planes, `+0x21f` leaf mode), clears the
//! result's four counts (`+0`, `+0x404`, `+0x808`, `+0xc0c`) and calls the
//! sphere walk [`super::volume_tree`] from the root, as a call transfer
//! resumed at the retail site after it. Object location needs the first
//! leaf. A volume query excluding the base structure needs the entire
//! leaf list but none of its surfaces.
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use crate::queries::regs::{lo, load};
use crate::queries::volume_query;
use runtime::CpuAbi;

pub const ENTRY: u32 = 0x001d_de10;
/// The sphere walk (`COLLISION_VOLUME_TREE`).
pub const TREE: u32 = super::volume_tree::ENTRY;
const AFTER_TREE: u32 = 0x001d_de6e;
pub const SITES: &[u32] = &[AFTER_TREE];
const FRAME: u32 = 0x228;
/// The lifted `0xbf510` calls at `0xbf55e` with a private stack result.
/// It replaces EAX with the leaf count, reads only the first leaf if
/// present and retries at the object's origin otherwise. The 2D walks
/// and all further leaves are dead work, even for a very large radius.
const OBJECT_LOCATION_RETURN: u32 = 0x000b_f563;
/// Like the first-leaf flag (1), skip the 2D references, but visit both
/// children of every straddled plane. The mode stays on the search frame
/// when the runner resumes a long walk in another batch.
pub(super) const ALL_LEAVES_ONLY: u8 = 2;

fn w(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => entry(c, g),
        AFTER_TREE => after_tree(c, g),
        _ => unimplemented!("collision: volume search: entered at {pc:#x}"),
    }
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if sim_collision::wide_level::named(c.eax).is_some() {
        return wide(c, g);
    }
    let mode = match g.u32(c.esp)? {
        OBJECT_LOCATION_RETURN => 1,
        // 16a440 passes its own stack scratch. Without the base BSP bit,
        // after_search ignores EAX and skips the consumer of the 2D lists.
        volume_query::AFTER_SEARCH if c.ebx == 0 && c.esi == w(c.esp, 0x24) => ALL_LEAVES_ONLY,
        _ => 0,
    };
    c.esp = c.esp.wrapping_sub(FRAME);
    load(c, 0, g.u32(w(c.esp, 0x230))?);
    push(c, g, c.ebx)?;
    c.ebx = 0;
    g.set_u16(w(c.esp, 8), c.ecx as u16)?;
    g.set_u32(w(c.esp, 4), c.eax)?;
    c.eax = g.u32(w(c.esp, 0x230))?;
    push(c, g, c.ebx)?;
    c.ecx = w(c.esp, 8);
    push(c, g, c.ecx)?;
    g.set_u32(w(c.esp, 0x14), c.edx)?;
    g.set_u32(w(c.esp, 0x18), c.eax)?;
    g.set_u32(w(c.esp, 0x1c), lo(c, 0))?;
    g.set_u32(w(c.esp, 0x20), c.esi)?;
    g.set_u32(w(c.esp, 0x24), c.ebx)?;
    g.set_u8(w(c.esp, 0x22b), mode)?;
    g.set_u32(w(c.esi, 0xc0c), c.ebx)?;
    g.set_u32(c.esi, c.ebx)?;
    g.set_u32(w(c.esi, 0x404), c.ebx)?;
    g.set_u32(w(c.esi, 0x808), c.ebx)?;
    call(c, g, TREE, AFTER_TREE)
}

/// A wide BSP (docs/engine/wide-geometry.md): the sphere walk reads the
/// guest BSP's blocks, which a wide BSP does not have, and has no wide
/// arm yet. The search logs the gap once and lists nothing: the four
/// counts 0, EAX 0, `ret 8`. Object location then finds no leaf.
fn wide(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    logging::gap!(
        (),
        "collision: volume search: the BSP at {:#x} is wide and the sphere walk has no wide arm; it lists nothing",
        c.eax
    );
    for at in [0, 0x404, 0x808, 0xc0c] {
        g.set_u32(w(c.esi, at), 0)?;
    }
    c.eax = 0;
    ret(g, c, 8)
}

/// `0x1dde6e`: EAX 1 when any of the first three counts is positive.
fn after_tree(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let mut any = false;
    for at in [0, 0x404, 0x808] {
        if g.u32(w(c.esi, at))? as i32 > c.ebx as i32 {
            any = true;
            break;
        }
    }
    c.eax = u32::from(any);
    c.ebx = pop(c, g)?;
    add_flags(c, c.esp, FRAME);
    c.esp = w(c.esp, FRAME);
    ret(g, c, 8)
}
