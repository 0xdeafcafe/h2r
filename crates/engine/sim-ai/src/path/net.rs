//! The pathfinding graph the route's smoothing walks (lane 3): sectors, links, vertices and hints,
//! as the structure BSP's pathfinding element (`[[0x4e0348]+0xc8]`) keeps them
//! (`tags::pathfinding::PathfindingData`, docs/formats/tags/pathfinding.md).
//!
//! [`Net`] is a borrowed view of the static data; [`crate::Nav`] will own it and lend it. The records
//! carry only the fields the ports read. Every index is retail's: a sector or link number is a `u16`
//! with `0xffff` for none, a hint number a `u16`/`i16` with `0xffff`/-1 for none.

/// One sector (retail's 8 bytes): flag bit 0 makes it walkable, bit 1 makes it depend on the
/// [`Gate`], bit 3 keeps the hints from being walked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetSector {
    /// `+0`.
    pub flags: u16,
    /// `+2`: the first of the sector's hints, -1 for none.
    pub hint: i16,
    /// `+4`: the first link of the sector's ring.
    pub first_link: u32,
}

/// One link, a directed edge between two vertices with a sector on each side (retail's 16 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetLink {
    /// `+0`, `+2`: the start and end vertex.
    pub v1: u16,
    pub v2: u16,
    /// `+4`: bit 6 ends a corner search at the vertex it reaches.
    pub flags: u16,
    /// `+6`: the link's hint, `0xffff` for none.
    pub hint: u16,
    /// `+8`: the next link around the vertex `v2` on the left, `+0xa` on the right (`0xffff` for none).
    pub forward: u16,
    pub reverse: u16,
    /// `+0xc`, `+0xe`: the sector on each side, `0xffff` for none.
    pub left: u16,
    pub right: u16,
}

impl Default for NetLink {
    fn default() -> Self {
        Self {
            v1: 0,
            v2: 0,
            flags: 0,
            hint: 0xffff,
            forward: 0xffff,
            reverse: 0xffff,
            left: 0xffff,
            right: 0xffff,
        }
    }
}

/// One compiled hint (retail's 20 bytes), as `2c3030` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetHint {
    /// `+0`: 0 for the kind `2c3030` follows from a link to its partner.
    pub kind: u16,
    /// `+2`: the next hint of the sector, -1 for none.
    pub next: i16,
    /// `+4`: a link whose vertex the corner search continues from.
    pub link: u32,
    /// `+8`: the link the search goes on along.
    pub partner: u32,
    /// `+0xc`, `+0x10`: the link the hint applies to, for a search that wants the first corner and for
    /// one that wants the second.
    pub ends: [u32; 2],
}

/// The runtime state of a sector's gate: `1fa6b0` (a lifted function of the AI's door and
/// zone tests), which a sector with flag bit 1 asks.
#[allow(async_fn_in_trait)]
pub trait Gate {
    /// `1fa6b0` (`ecx` the sector, `edx` the pathfinding element): whether the sector's gate is shut,
    /// from its first hint of kind 7 and the bit that hint names in the BSP's table. A sector with no
    /// such hint is not shut.
    async fn sector_closed(&mut self, sector: u16) -> bool;
}

/// A borrowed view of the pathfinding element.
#[derive(Clone, Copy, Debug)]
pub struct Net<'a> {
    pub sectors: &'a [NetSector],
    pub links: &'a [NetLink],
    /// The 12-byte points of the element's `+0x2c` block.
    pub vertices: &'a [[f32; 3]],
    pub hints: &'a [NetHint],
}

impl Net<'_> {
    /// The test `2c3030` repeats before every sector it uses: the sector exists, is walkable (bit 0)
    /// and, when bit 1 is set, its gate is not shut.
    pub async fn passable<G: Gate>(&self, gate: &mut G, sector: u16) -> bool {
        if sector == 0xffff {
            return false;
        }
        let flags = self.sectors[sector as usize].flags;
        if flags & 1 == 0 {
            return false;
        }
        flags & 2 == 0 || !gate.sector_closed(sector).await
    }

    /// A vertex's `x` and `y`.
    pub fn point(&self, vertex: u32) -> [f32; 2] {
        let v = self.vertices[vertex as usize];
        [v[0], v[1]]
    }
}
