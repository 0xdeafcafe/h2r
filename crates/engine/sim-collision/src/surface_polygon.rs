//! Walk a collision surface in winding order, emitting one point per edge.

pub struct Incident<E> {
    pub edge: E,
    pub surface: u32,
    pub right_surface: u32,
}

pub struct Links {
    pub next: u32,
    pub first: u32,
}

/// Resolve the incident side before fetching a vertex. The next edge
/// and ring origin are sampled after the point has been delivered.
pub trait SurfaceRing {
    type Edge;
    type Error;

    fn incident(&mut self, index: u32, count: u32) -> Result<Incident<Self::Edge>, Self::Error>;
    fn emit(&mut self, edge: Self::Edge, side: usize, slot: i16) -> Result<Links, Self::Error>;
}

pub fn surface_polygon<R: SurfaceRing>(first: u32, mut ring: R) -> Result<u32, R::Error> {
    let mut index = first;
    let mut count = 0u32;
    loop {
        let Incident {
            edge,
            surface,
            right_surface,
        } = ring.incident(index, count)?;
        let side = usize::from(right_surface == surface);
        let links = ring.emit(edge, side, count as i16)?;
        count = count.wrapping_add(1);
        if links.next == links.first {
            return Ok(count);
        }
        index = links.next;
    }
}
