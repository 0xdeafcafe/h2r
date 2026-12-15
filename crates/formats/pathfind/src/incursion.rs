//! The fixed front flights in the Incursion starter. Each strip has its
//! own physical surface rows. No static leaf or MOPP points at these rows.
use crate::{corridor, generate};
use tags::{collision::Bsp, pathfinding::PathfindingData};

pub type Quad = [[f32; 3]; 4];
pub const OFFSETS: [i32; 4] = [23, -23, 34, -34];
const COUNT: usize = 4 * OFFSETS.len();

#[derive(Clone, Copy, Debug)]
pub struct Flight {
    pub quads: [Quad; 5],
    pub surfaces: [u16; 5],
    pub sectors: [u16; 5],
}

/// The last quad is a disconnected check directly below dispatch.
pub fn quads(index: u8, y: i32) -> Result<[Quad; 5], String> {
    if !(1..=4).contains(&index) || !OFFSETS.contains(&y) {
        return Err("expected Incursion destination 1..4 and y ±23 or ±34".into());
    }
    let x = 224. + 256. * f32::from(index - 1);
    let y = y as f32;
    let strip = |a, b, low, high| {
        [
            [a, y - 0.6, low],
            [b, y - 0.6, high],
            [b, y + 0.6, high],
            [a, y + 0.6, low],
        ]
    };
    Ok([
        strip(x + 62., x + 64., 4., 4.),
        strip(x + 64., x + 68., 4., 4.),
        strip(x + 68., x + 104., 4., 7.5),
        strip(x + 104., x + 117., 7.5, 7.5),
        strip(x + 116. - 0.6, x + 116. + 0.6, 4.03, 4.03),
    ])
}

/// Run only after compiling the pad's physical collision.
pub fn append(bsp: &mut Bsp) -> Result<(), String> {
    let mut rows = Vec::with_capacity(COUNT * 5);
    for index in 1..=4 {
        for y in OFFSETS {
            rows.extend(quads(index, y)?);
        }
    }
    corridor::append_quads(bsp, &rows, 0)?;
    Ok(())
}

/// Verify the pad alone is still a valid spatial tree, and the complete
/// suffix (including winding, planes and offsets) matches this layout.
pub fn tables(bsp: &Bsp, checksum: u32) -> Result<PathfindingData, String> {
    let mut pad = bsp.clone();
    let prefix = |n: usize, per: usize| {
        n.checked_sub(COUNT * per)
            .ok_or("missing Incursion surface records")
    };
    pad.planes.truncate(prefix(bsp.planes.len(), 5)?);
    pad.surfaces.truncate(prefix(bsp.surfaces.len(), 5)?);
    pad.edges.truncate(prefix(bsp.edges.len(), 17)?);
    pad.vertices.truncate(prefix(bsp.vertices.len(), 14)?);
    let errors = pad.validate(1);
    if pad.surfaces.is_empty() || !errors.is_empty() {
        return Err(format!("invalid Incursion pad: {}", errors.join(", ")));
    }
    append(&mut pad)?;
    if &pad != bsp {
        return Err("Incursion surface rows differ from the checked layout".into());
    }
    let pf = generate::generate(bsp, 0, checksum, &generate::Options::default())
        .map_err(|e| e.to_string())?;
    let errors = pf.validate(Some(bsp.surfaces.len()));
    if !errors.is_empty() {
        return Err(errors.join(", "));
    }
    for index in 1..=4 {
        for y in OFFSETS {
            flight(&pf, index, y)?;
        }
    }
    Ok(pf)
}

/// Resolve actual global refs from a verified table and follow both rings.
pub fn flight(pf: &PathfindingData, index: u8, y: i32) -> Result<Flight, String> {
    let quads = quads(index, y)?;
    let offset = OFFSETS.iter().position(|&v| v == y).ok_or("bad flight")?;
    let first = pf
        .refs
        .len()
        .checked_sub(COUNT * 5)
        .ok_or("missing flight refs")?
        + 5 * (usize::from(index - 1) * OFFSETS.len() + offset);
    if first + 5 > 0x7fff {
        return Err("flight surface overflow".into());
    }
    let surfaces = std::array::from_fn(|i| (first + i) as u16);
    let [a, b, c, d, e] = surfaces.map(usize::from);
    let mut route = corridor::walk(pf, &[a, b, c, d], 1.1)?;
    corridor::walk(pf, &[d, c, b, a], 1.1)?;
    route.extend(corridor::walk(pf, &[e], 1.1)?);
    for (i, &k) in route.iter().enumerate() {
        if k >= 0xffff || pf.sectors[k].flags & 1 == 0 || route[..i].contains(&k) {
            return Err("invalid Incursion floor sector".into());
        }
        let ring = pf.sector_ring(k).ok_or("broken flight ring")?;
        if ring.len() != 4
            || ring.iter().any(|&link| {
                let l = pf.links[link];
                let other = if l.left_sector as usize == k {
                    l.right_sector
                } else {
                    l.left_sector
                };
                other != u16::MAX && (i == 4 || !route[..4].contains(&usize::from(other)))
            })
        {
            return Err("unexpected flight neighbour".into());
        }
    }
    Ok(Flight {
        quads,
        surfaces,
        sectors: std::array::from_fn(|i| route[i] as u16),
    })
}
