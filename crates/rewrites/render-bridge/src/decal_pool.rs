//! The vertex space of a new dynamic decal, with no device
//! (docs/rewrites/native-render/objects/native-decals.md, "Creation").
//!
//! The decal build `0x00180d80` (from the decal add `0x0017ee20`) takes an
//! allocation in the decal pool's allocator (`0x0013d370` on
//! `[0x00509448]`), makes the record (`0x0017cfa0`), and asks `0x000439d0`
//! where that allocation's vertices go. It then writes the quads there and
//! transforms them in place. The pool is game state: `0x00043890` carves
//! its `0x14000` bytes from the top of the game-state arena and keeps the
//! stream header at `[0x00509444]` (`+4` the physical base), so checkpoints
//! save the vertices with the records.
//!
//! `0x000439d0` is the one place on that path that touches the device: it
//! pushes `NV097_BREAK_VERTEX_BUFFER_CACHE` (`0x00041710`, value 0) through
//! `[0x00407488]`, the device that is never made, and faulted there. The
//! [`DecalPool`] implementation keeps its answer and its stamp and leaves
//! that push out: the frame reads the vertices from the pool when it
//! extracts the view (`scene_extract::decals`), so there is no vertex
//! cache to break.
//!
//! | Kept | Dropped |
//! |---|---|
//! | the address `[[0x00509444]+4] \| 0x80000000` plus the allocation's offset (`+8`) shifted by `[geometry+0x34]` | the push-buffer method and its `MakeRequestedSpace` |
//! | the allocation's stamp `+0x14` = `[geometry+0x38]` | |
//!
//! A call before the pool exists panics, named `decal pool: <cause>`.

use guest_layout::memory::{GuestMemory, MemFault};
use hooks::points;
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};

pub const ID: &str = "decal-pool";

/// The pool's allocator (`0x0013d170`'s record): its allocation array at
/// `+0x64` (data `+0x44`, 24 bytes an allocation), the offset shift at
/// `+0x34`, the stamp at `+0x38`.
pub const GEOMETRY: u32 = 0x0050_9448;
/// The pool's stream header; `+4` the physical base of its vertices.
pub const STREAM: u32 = 0x0050_9444;
/// Bytes of one allocation record.
const ALLOCATION_SIZE: u32 = 24;

/// Where allocation `allocation`'s vertices are, as `0x000439d0` answers,
/// with its stamp written. `None` when the pool is not made yet.
pub fn vertex_space(m: &mut dyn GuestMemory, allocation: u32) -> Result<Option<u32>, MemFault> {
    let (geometry, stream) = (m.u32(GEOMETRY)?, m.u32(STREAM)?);
    if geometry == 0 || stream == 0 {
        return Ok(None);
    }
    let allocations = m.u32(m.u32(geometry + 0x64)? + 0x44)?;
    let record = allocations.wrapping_add((allocation & 0xffff) * ALLOCATION_SIZE);
    // `shl esi,cl`: the count is taken modulo 32.
    let offset = m.u32(record + 8)? << (m.u32(geometry + 0x34)? & 0x1f);
    let stamp = m.u32(geometry + 0x38)?;
    m.set_u32(record + 0x14, stamp)?;
    let base = m.u32(stream + 4)? | 0x8000_0000;
    Ok(Some(base.wrapping_add(offset)))
}

/// The feature: `0x000439d0` as [`vertex_space`], every run (the decal
/// build runs in the tick, with or without a renderer).
pub struct DecalPool;

impl Feature for DecalPool {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            ID,
            "A new decal's vertex space in the game-state pool, with no device",
        )
        .always_on()
        .doc("docs/rewrites/native-render/objects/native-decals.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The pool is guest game state, saved with it.
        b.snapshot(SnapshotPolicy::Stateless);
        b.raw()
            .implement(
                &points::DECAL_VERTEX_SPACE,
                "decal_pool_vertex_space",
                |cpu, ctx, _| {
                    let rt = std::sync::Arc::clone(ctx.runtime());
                    let mut mem = rt.memory();
                    let m: &mut dyn GuestMemory = &mut *mem;
                    let at = vertex_space(m, cpu.eax).map_err(|f| runtime::GuestFault {
                        addr: f.addr,
                        len: f.len as usize,
                        access: if f.write {
                            runtime::guest::Access::Write
                        } else {
                            runtime::guest::Access::Read
                        },
                        reason: runtime::guest::FaultReason::Unmapped,
                    })?;
                    let Some(at) = at else {
                        unimplemented!(
                            "decal pool: a decal's vertex space before 0x00043890 made the pool"
                        )
                    };
                    cpu.eax = at;
                    mem.ret(cpu, 0)
                },
            )
            .replaces_guest();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const GEO: u32 = 0x0060_0000;
    const ARRAY: u32 = 0x0060_0100;
    const ALLOCS: u32 = 0x0060_1000;
    const HEADER: u32 = 0x0060_2000;
    /// The pool's physical base and its cached alias.
    const PHYSICAL: u32 = 0x0123_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x0050_9000, 0x1000).map(GEO, 0x3000);
        g
    }

    fn pool(g: &mut FakeGuest) {
        g.set_u32(GEOMETRY, GEO).unwrap();
        g.set_u32(STREAM, HEADER).unwrap();
        g.set_u32(HEADER + 4, PHYSICAL).unwrap();
        g.set_u32(GEO + 0x64, ARRAY).unwrap();
        g.set_u32(ARRAY + 0x44, ALLOCS).unwrap();
        g.set_u32(GEO + 0x34, 6).unwrap();
        g.set_u32(GEO + 0x38, 0x77).unwrap();
    }

    #[test]
    fn the_space_is_the_pools_alias_plus_the_allocations_offset() {
        let mut g = guest();
        pool(&mut g);
        // Allocation 5 at unit 3: 3 << 6 bytes in. Only the low word
        // names the allocation.
        g.set_u32(ALLOCS + 5 * ALLOCATION_SIZE + 8, 3).unwrap();
        let at = vertex_space(&mut g, 0xabcd_0005).unwrap();
        assert_eq!(at, Some((0x8000_0000 | PHYSICAL) + (3 << 6)));
        assert_eq!(
            g.u32(ALLOCS + 5 * ALLOCATION_SIZE + 0x14).unwrap(),
            0x77,
            "the allocation's stamp"
        );
    }

    #[test]
    fn the_space_never_reads_the_device() {
        // The device word's page (`0x00407488`) and the pool's vertices
        // are unmapped: the fake guest faults on any touch of either.
        let mut g = guest();
        pool(&mut g);
        g.set_u32(ALLOCS + 8, 1).unwrap();
        assert_eq!(
            vertex_space(&mut g, 0).unwrap(),
            Some((0x8000_0000 | PHYSICAL) + 0x40)
        );
        assert_eq!(g.u32(ALLOCS + 0x14).unwrap(), 0x77);
        assert_eq!(
            g.u32(ALLOCS + ALLOCATION_SIZE + 0x14).unwrap(),
            0,
            "other allocations keep theirs"
        );
    }

    #[test]
    fn no_pool_is_no_space() {
        let mut g = guest();
        assert_eq!(vertex_space(&mut g, 0).unwrap(), None);
    }
}
