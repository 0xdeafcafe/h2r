//! What the pane break `0x00184060` (`PANE_BREAK`) and its shatter
//! `0x00184440` read of a BSP (docs/engine/wide-geometry.md, "Glass").
//!
//! The typed break (`sim_bridge::sim_glass`) reads the seed surface's
//! material, then floods the pane's surfaces, edges, vertices and planes,
//! through one trait, [`PaneGeometry`]. [`Geometry::of`] picks the reader
//! for the BSP header the guest names: a retail header is read as the
//! lifted bodies read it ([`GuestBsp`]: the same addresses, `movsx` and
//! `movzx` as retail loads each word); a wide map's empty header names a
//! wide BSP in the installed level ([`WideGeo`]), whose ids are 32 bits.
//!
//! A wide hit's seed word is none (J writes no surface word for it), so
//! [`WideGeo::seed`] finds the pane's surface: the latest wide hit of this
//! tick on the pane, else the BSP's first surface of the pane.

use std::sync::Arc;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_collision::Bsp;
use sim_collision::bsp::wide::{WideEdge, WideVertex};
use sim_collision::bsp::{SURFACE_BREAKABLE, Surface};
use sim_collision::wide_level::{self, WideEdges};

/// No surface, edge or vertex.
pub const NONE: u32 = u32::MAX;

/// A BSP header's blocks the break reads: the planes' pointer, the
/// surfaces', the edges' and the vertices'.
pub const PLANES: u32 = 0x0c;
pub const SURFACES: u32 = 0x2c;
pub const EDGES: u32 = 0x34;
pub const VERTICES: u32 = 0x3c;

/// One surface, as the break reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneSurface {
    /// The plane (retail: `+0`'s low 15 bits).
    pub plane: u32,
    /// The surface faces against its plane (retail: `+0`'s bit 15).
    pub flipped: bool,
    /// Retail: `+2`, `movzx`.
    pub first_edge: u32,
    /// Retail: `+4`.
    pub flags: u8,
    /// The pane's index (retail: `+5`).
    pub breakable: u8,
    /// The material (retail: `+6`, `movsx`).
    pub material: i32,
}

/// One edge, as the break reads it: the vertices and edges `movzx`, the
/// surfaces `movsx` (none is `u32::MAX`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneEdge {
    /// Start and end.
    pub vertex: [u32; 2],
    /// The next edge round the left and the right surface.
    pub edge: [u32; 2],
    /// Left and right.
    pub surface: [u32; 2],
}

/// A read the geometry cannot answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// A guest word that does not read.
    Guest(MemFault),
    /// An index past a wide BSP's block, named.
    Wide { what: &'static str, index: u32 },
}

impl From<MemFault> for Unread {
    fn from(f: MemFault) -> Self {
        Unread::Guest(f)
    }
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unread::Guest(m) => write!(f, "guest word {:#010x} does not read", m.addr),
            Unread::Wide { what, index } => write!(f, "{what} {index} is past the wide BSP"),
        }
    }
}

/// The surfaces, planes, edges and vertices the break reads, by index.
pub trait PaneGeometry {
    fn surface(&self, surface: u32) -> Result<PaneSurface, Unread>;
    fn plane(&self, plane: u32) -> Result<[u32; 4], Unread>;
    fn edge(&self, edge: u32) -> Result<PaneEdge, Unread>;
    fn vertex(&self, vertex: u32) -> Result<[u32; 3], Unread>;
    /// How many surfaces the BSP has (retail: the surface block's count,
    /// the word before its pointer).
    fn surface_count(&self) -> Result<u32, Unread>;
}

/// A retail BSP header in guest memory, read at retail's addresses with no
/// bounds check, as the lifted bodies read it.
pub struct GuestBsp<'a> {
    pub mem: &'a dyn GuestMemory,
    pub header: u32,
}

impl GuestBsp<'_> {
    fn row(&self, block: u32, index: u32, bytes: u32) -> Result<u32, MemFault> {
        Ok(self.mem.u32(self.header.wrapping_add(block))?.wrapping_add(index.wrapping_mul(bytes)))
    }

    fn words<const N: usize>(&self, at: u32) -> Result<[u32; N], MemFault> {
        let mut out = [0; N];
        for (i, w) in out.iter_mut().enumerate() {
            *w = self.mem.u32(at.wrapping_add(4 * i as u32))?;
        }
        Ok(out)
    }
}

impl PaneGeometry for GuestBsp<'_> {
    fn surface(&self, surface: u32) -> Result<PaneSurface, Unread> {
        let at = self.row(SURFACES, surface, 8)?;
        let plane = self.mem.u16(at)?;
        Ok(PaneSurface {
            plane: u32::from(plane & 0x7fff),
            flipped: plane & 0x8000 != 0,
            first_edge: u32::from(self.mem.u16(at.wrapping_add(2))?),
            flags: self.mem.u8(at.wrapping_add(4))?,
            breakable: self.mem.u8(at.wrapping_add(5))?,
            material: i32::from(self.mem.u16(at.wrapping_add(6))? as i16),
        })
    }

    fn plane(&self, plane: u32) -> Result<[u32; 4], Unread> {
        Ok(self.words(self.row(PLANES, plane, 16)?)?)
    }

    fn edge(&self, edge: u32) -> Result<PaneEdge, Unread> {
        let at = self.row(EDGES, edge, 12)?;
        let h = |o: u32| self.mem.u16(at.wrapping_add(o));
        let s = |o: u32| h(o).map(|v| v as i16 as i32 as u32);
        Ok(PaneEdge {
            vertex: [u32::from(h(0)?), u32::from(h(2)?)],
            edge: [u32::from(h(4)?), u32::from(h(6)?)],
            surface: [s(8)?, s(10)?],
        })
    }

    fn vertex(&self, vertex: u32) -> Result<[u32; 3], Unread> {
        Ok(self.words(self.row(VERTICES, vertex, 16)?)?)
    }

    fn surface_count(&self) -> Result<u32, Unread> {
        Ok(self.mem.u32(self.header.wrapping_add(SURFACES - 4))?)
    }
}

/// A wide BSP of the installed level: its surfaces and planes, and the
/// collision block's edges and vertices.
#[derive(Clone)]
pub struct WideGeo {
    /// Its id in the installed level.
    pub id: u32,
    pub bsp: Arc<Bsp>,
    pub edges: Arc<WideEdges>,
}

impl WideGeo {
    /// The wide BSP the guest names by `header` (its empty header's
    /// pointer). None with no wide level installed or for a retail header;
    /// a named BSP with no edges is a refusal by name.
    pub fn named(header: u32) -> Result<Option<WideGeo>, Unread> {
        if header == 0 {
            return Ok(None);
        }
        let Some(level) = wide_level::level() else { return Ok(None) };
        let Some((id, bsp)) = level.named(header) else { return Ok(None) };
        let edges = level.edges(id).ok_or(Unread::Wide { what: "the edges of BSP", index: id })?;
        Ok(Some(WideGeo { id, bsp: Arc::clone(bsp), edges: Arc::clone(edges) }))
    }

    /// Its blocks, borrowed.
    pub fn view(&self) -> WideView<'_> {
        WideView { surfaces: &self.bsp.surfaces, planes: &self.bsp.planes, edges: &self.edges.edges, vertices: &self.edges.vertices }
    }

    /// The surface a break of pane `breakable` starts its flood from on a
    /// wide BSP, whose callers pass no seed: the latest wide hit of `tick`
    /// on this BSP and pane, else the first surface of the pane
    /// ([`WideView::first_of_pane`]). None when the BSP has no surface of
    /// the pane.
    pub fn seed(&self, breakable: u32, tick: u32) -> Option<u32> {
        let index = u8::try_from(breakable).ok()?;
        if let Some(hit) = wide_level::hits().latest_pane(self.id, index, tick) {
            return Some(hit.surface.get());
        }
        self.view().first_of_pane(breakable)
    }
}

/// A wide BSP's blocks: 32-bit ids, every index checked against its block.
#[derive(Clone, Copy)]
pub struct WideView<'a> {
    pub surfaces: &'a [Surface],
    pub planes: &'a [[u32; 4]],
    pub edges: &'a [WideEdge],
    pub vertices: &'a [WideVertex],
}

impl WideView<'_> {
    /// The first surface with the breakable flag and index `breakable`.
    pub fn first_of_pane(&self, breakable: u32) -> Option<u32> {
        let index = u8::try_from(breakable).ok()?;
        self.surfaces
            .iter()
            .position(|s| s.flags & SURFACE_BREAKABLE != 0 && s.breakable == index)
            .map(|i| i as u32)
    }
}

impl PaneGeometry for WideView<'_> {
    fn surface(&self, surface: u32) -> Result<PaneSurface, Unread> {
        let s = self.surfaces.get(surface as usize).ok_or(Unread::Wide { what: "surface", index: surface })?;
        Ok(PaneSurface {
            plane: s.plane,
            flipped: s.flipped(),
            first_edge: s.first_edge,
            flags: s.flags,
            breakable: s.breakable,
            material: i32::from(s.material as i16),
        })
    }

    fn plane(&self, plane: u32) -> Result<[u32; 4], Unread> {
        self.planes.get(plane as usize).copied().ok_or(Unread::Wide { what: "plane", index: plane })
    }

    fn edge(&self, edge: u32) -> Result<PaneEdge, Unread> {
        let e = self.edges.get(edge as usize).ok_or(Unread::Wide { what: "edge", index: edge })?;
        Ok(PaneEdge { vertex: e.vertex, edge: e.edge, surface: e.surface })
    }

    fn vertex(&self, vertex: u32) -> Result<[u32; 3], Unread> {
        self.vertices.get(vertex as usize).map(|v| v.point).ok_or(Unread::Wide { what: "vertex", index: vertex })
    }

    fn surface_count(&self) -> Result<u32, Unread> {
        u32::try_from(self.surfaces.len()).map_err(|_| Unread::Wide { what: "the surface count", index: u32::MAX })
    }
}

/// The reader for the BSP whose header the guest names.
pub enum Geometry<'a> {
    Guest(GuestBsp<'a>),
    Wide(WideGeo),
}

impl<'a> Geometry<'a> {
    /// [`WideGeo::named`] when the header names a wide BSP, else the guest
    /// header itself.
    pub fn of(mem: &'a dyn GuestMemory, header: u32) -> Result<Geometry<'a>, Unread> {
        Ok(match WideGeo::named(header)? {
            Some(w) => Geometry::Wide(w),
            None => Geometry::Guest(GuestBsp { mem, header }),
        })
    }
}

impl PaneGeometry for Geometry<'_> {
    fn surface(&self, surface: u32) -> Result<PaneSurface, Unread> {
        match self {
            Geometry::Guest(g) => g.surface(surface),
            Geometry::Wide(w) => w.view().surface(surface),
        }
    }
    fn plane(&self, plane: u32) -> Result<[u32; 4], Unread> {
        match self {
            Geometry::Guest(g) => g.plane(plane),
            Geometry::Wide(w) => w.view().plane(plane),
        }
    }
    fn edge(&self, edge: u32) -> Result<PaneEdge, Unread> {
        match self {
            Geometry::Guest(g) => g.edge(edge),
            Geometry::Wide(w) => w.view().edge(edge),
        }
    }
    fn vertex(&self, vertex: u32) -> Result<[u32; 3], Unread> {
        match self {
            Geometry::Guest(g) => g.vertex(vertex),
            Geometry::Wide(w) => w.view().vertex(vertex),
        }
    }

    fn surface_count(&self) -> Result<u32, Unread> {
        match self {
            Geometry::Guest(g) => g.surface_count(),
            Geometry::Wide(w) => w.view().surface_count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const HEADER: u32 = 0x0010_0000;
    const BLOCKS: u32 = 0x0010_1000;

    /// A guest header whose surface 1 is a flipped pane on plane 2, its
    /// edge 3 with a none surface, and its vertex 4.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(HEADER, 0x40).map(BLOCKS, 0x400);
        for (block, at) in [(PLANES, BLOCKS), (SURFACES, BLOCKS + 0x100), (EDGES, BLOCKS + 0x200), (VERTICES, BLOCKS + 0x300)] {
            g.put_u32(HEADER + block, at);
        }
        g.put_u32(HEADER + SURFACES - 4, 2);
        let s = BLOCKS + 0x100 + 8;
        g.put_u16(s, 0x8002).put_u16(s + 2, 0xfffe).put_u8(s + 4, 8).put_u8(s + 5, 7).put_u16(s + 6, 0xffff);
        for i in 0..4 {
            g.put_u32(BLOCKS + 2 * 16 + 4 * i, 0x100 + i);
        }
        let e = BLOCKS + 0x200 + 3 * 12;
        for (i, w) in [9u16, 0x8001, 5, 6, 1, 0xffff].into_iter().enumerate() {
            g.put_u16(e + 2 * i as u32, w);
        }
        for i in 0..3 {
            g.put_u32(BLOCKS + 0x300 + 4 * 16 + 4 * i, 0x200 + i);
        }
        g
    }

    #[test]
    fn a_retail_header_is_read_as_the_lifted_break_loads_each_word() {
        let g = guest();
        let bsp = GuestBsp { mem: &g, header: HEADER };
        let s = bsp.surface(1).unwrap();
        assert_eq!(
            s,
            PaneSurface { plane: 2, flipped: true, first_edge: 0xfffe, flags: 8, breakable: 7, material: -1 },
            "the edge zero-extended, the material sign-extended"
        );
        assert_eq!(bsp.plane(2).unwrap(), [0x100, 0x101, 0x102, 0x103]);
        assert_eq!(
            bsp.edge(3).unwrap(),
            PaneEdge { vertex: [9, 0x8001], edge: [5, 6], surface: [1, NONE] },
            "the vertices zero-extended, the surfaces sign-extended"
        );
        assert_eq!(bsp.vertex(4).unwrap(), [0x200, 0x201, 0x202]);
        assert_eq!(bsp.surface_count().unwrap(), 2, "the word before the surfaces' pointer");
        assert!(matches!(GuestBsp { mem: &g, header: 0x0020_0000 }.surface(0), Err(Unread::Guest(_))));
    }

    #[test]
    fn a_wide_bsp_answers_the_same_reads_with_32_bit_ids_and_names_what_is_past_it() {
        let mut planes = vec![[0; 4]; 3];
        planes[2] = [0x100, 0x101, 0x102, 0x103];
        let mut surfaces = vec![Surface::default(); 70_000];
        let s = &mut surfaces[69_999];
        s.plane = 2;
        s.flip = 1;
        s.first_edge = 80_000;
        s.flags = 8;
        s.breakable = 7;
        s.material = 3;
        let mut edges = vec![WideEdge::default(); 80_001];
        edges[80_000] = WideEdge { vertex: [4, 0], edge: [80_000, 1], surface: [69_999, NONE] };
        let mut vertices = vec![WideVertex::default(); 5];
        vertices[4].point = [0x200, 0x201, 0x202];
        let geo = WideView { surfaces: &surfaces, planes: &planes, edges: &edges, vertices: &vertices };
        assert_eq!(
            geo.surface(69_999).unwrap(),
            PaneSurface { plane: 2, flipped: true, first_edge: 80_000, flags: 8, breakable: 7, material: 3 }
        );
        assert_eq!(geo.plane(2).unwrap(), [0x100, 0x101, 0x102, 0x103]);
        assert_eq!(geo.edge(80_000).unwrap().surface, [69_999, NONE]);
        assert_eq!(geo.vertex(4).unwrap(), [0x200, 0x201, 0x202]);
        assert_eq!(geo.surface_count().unwrap(), 70_000);
        assert_eq!(geo.surface(70_000), Err(Unread::Wide { what: "surface", index: 70_000 }));
        assert_eq!(geo.vertex(5), Err(Unread::Wide { what: "vertex", index: 5 }));
        // With no hit to seed it, the pane's first surface does.
        assert_eq!(geo.first_of_pane(7), Some(69_999));
        assert_eq!(geo.first_of_pane(6), None);
        assert_eq!(geo.first_of_pane(0x107), None, "an index past a byte names no pane");
    }
}
