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
use crate::queries::volume_query::{self, records};
use runtime::CpuAbi;
use sim_collision::bsp::Bsp;
use sim_collision::bsp::volume::{Found, Mode, PaneMask};
use sim_collision::{Fault, GuestRead};
use sim_collision::wide_level::WideEdges;
use sim_core::det::Fp;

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
    let mode = match g.u32(c.esp)? {
        OBJECT_LOCATION_RETURN => 1,
        // 16a440 passes its own stack scratch. Without the base BSP bit,
        // after_search ignores EAX and skips the consumer of the 2D lists.
        volume_query::AFTER_SEARCH if c.ebx == 0 && c.esi == w(c.esp, 0x24) => ALL_LEAVES_ONLY,
        _ => 0,
    };
    if let Some((bsp, topology)) = sim_collision::wide_level::named_edges(c.eax) {
        return wide(c, g, mode, &bsp, &topology);
    }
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

/// The instance test `0x16a0a0` calls the search here, then `0x245aa0`
/// (the records) when EAX is 1, with its placement matrix in EDI.
const INSTANCE_TEST_RETURN: u32 = 0x0016_a24a;

/// A wide BSP (docs/engine/wide-geometry.md, "The entries on a wide
/// BSP"): the sphere walk reads guest blocks a wide BSP does not have, so
/// the search runs on the BSP's own arrays under the caller's breakable
/// count (CX) and mask (EDX), so a broken pane lists nothing
/// ([`Bsp::volume_search_masked`], docs/engine/wide-geometry.md, "Glass"), and
/// writes the four lists and EAX as the walk leaves them, then `ret 8`.
/// Every listed word is an id (surface, edge, vertex, leaf), none an
/// address. A search that bails is a named gap and lists nothing.
///
/// Called from the instance test, the search also writes the records the
/// lifted `0x245aa0` would then read from guest blocks (`records`, with
/// the test's matrix and arguments) and returns EAX 0, so the test skips
/// that call. The test's one caller, the volume query (Rust), reads
/// neither its EAX nor its EDX.
fn wide(c: &mut CpuAbi, g: &mut impl Memory, mode: u8, bsp: &Bsp, topology: &WideEdges) -> Result {
    let at = g.u32(w(c.esp, 4))?;
    let center = [g.u32(at)?, g.u32(w(at, 4))?, g.u32(w(at, 8))?];
    let radius = g.u32(w(c.esp, 8))?;
    let mode = match mode {
        1 => Mode::FirstLeaf,
        ALL_LEAVES_ONLY => Mode::AllLeaves,
        _ => Mode::All,
    };
    let mut fp = Fp::for_guest(c.mxcsr);
    let words = Words(&*g);
    let panes = PaneMask { g: &words, mask: c.edx, count: c.ecx as u16 };
    let searched =
        bsp.volume_search_masked(&topology.edges, &topology.vertices, &mut fp, center, radius, mode, Some(panes));
    let found = match searched {
        Ok(found) => {
            c.mxcsr = fp.mxcsr().unwrap_or(c.mxcsr);
            found
        }
        Err(bail) => logging::gap!(
            Found::default(),
            "collision: volume search: the wide BSP at {:#x} bails ({:?}); it lists nothing",
            c.eax,
            bail
        ),
    };
    for (at, list) in [(0, &found.surfaces), (0x404, &found.edges), (0x808, &found.vertices), (0xc0c, &found.leaves)] {
        g.set_u32(w(c.esi, at), list.len() as u32)?;
        for (i, &id) in list.iter().enumerate() {
            g.set_u32(w(c.esi, at + 4 + 4 * i as u32), id)?;
        }
    }
    c.eax = u32::from(found.any());
    if c.eax != 0 && g.u32(c.esp)? == INSTANCE_TEST_RETURN {
        // The test's frame after `ret 8`: its arguments 2, 3 and the block.
        let frame = w(c.esp, 12);
        let a = records::Args {
            matrix: c.edi,
            height: g.u32(w(frame, 0x1070))?,
            value: g.u32(w(frame, 0x1074))?,
            first: u32::MAX,
            second: u32::MAX,
            block: g.u32(w(frame, 0x1078))?,
        };
        let lists = records::Lists {
            surfaces: &found.surfaces,
            edges: &found.edges,
            vertices: &found.vertices,
        };
        records::write(c, g, bsp, topology, &lists, c.esi, &a)?;
        c.eax = 0;
    }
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

/// Guest memory as the wide search reads a breakable mask word.
struct Words<'a, M>(&'a M);

impl<M: Memory> GuestRead for Words<'_, M> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> std::result::Result<(), Fault> {
        self.0.read_bytes(addr, dst, 1).map_err(|_| Fault { addr })
    }
}
