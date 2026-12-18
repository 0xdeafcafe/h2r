//! A camp on the east plain of a 96 or 128 wu island, the island's second
//! encounter area. It sits on its own flat pair like the beach, past the
//! bay behind the lookout. A 64 wu island has no ground there, so binding
//! finds no floor and the camp stays unused.
use super::{BEACH_OFFSETS, Beach, JOINS, Quad, pair};
use tags::pathfinding::PathfindingData;

pub const CAMPS: usize = 4 * BEACH_OFFSETS.len();
/// The camp's centre about the island centre (ISLAND_U, ISLAND_V), with v
/// mirrored on the south bank. The two quads meet on the patch seam at
/// x = 32, so each lies on a single terrain patch.
pub const CAMP_OFFSET: [f32; 2] = [32., 35.5];
/// Half the camp's footprint: two 5.5 by 5 quads.
pub const CAMP_HALF: [f32; 2] = [5.5, 2.5];
pub const CAMP_Z: f32 = 2.5;

/// Ordinal in the appended camp banks, relative to the first camp zone.
pub fn camp_index(index: u8, y: i32) -> Option<usize> {
    super::beach_index(index, y)
}

fn centre(index: u8, y: i32) -> Result<(f32, f32), String> {
    camp_index(index, y).ok_or("unknown Incursion camp")?;
    let side = y.signum() as f32;
    Ok((
        224. + 256. * f32::from(index - 1) + 128. + CAMP_OFFSET[0],
        side * (384. + CAMP_OFFSET[1]),
    ))
}

pub fn camp_quads(index: u8, y: i32) -> Result<[Quad; 2], String> {
    let (x, y) = centre(index, y)?;
    let [w, d] = CAMP_HALF;
    let (a, b) = (y - d, y + d);
    Ok([x - w, x].map(|u| {
        [
            [u, a, CAMP_Z],
            [u + w, a, CAMP_Z],
            [u + w, b, CAMP_Z],
            [u, b, CAMP_Z],
        ]
    }))
}

/// Two guards at the seaward corners look back down the trail from the
/// landing. The two alternates hold the inland half. Even posts use the
/// west sector and odd posts the east, as on the beach.
pub fn camp_posts(index: u8, y: i32) -> Result<[[f32; 3]; 4], String> {
    let (x, cy) = centre(index, y)?;
    let side = cy.signum();
    Ok([[-4., -1.5], [4., -1.5], [-2.5, 1.25], [2.5, 1.25]]
        .map(|[dx, dy]| [x + dx, cy + side * dy, CAMP_Z]))
}

pub fn camp(pf: &PathfindingData, index: u8, y: i32) -> Result<Beach, String> {
    let ordinal = camp_index(index, y).ok_or("unknown Incursion camp")?;
    let strip = pair(
        pf,
        camp_quads(index, y)?,
        usize::from(JOINS) + super::BEACHES + ordinal,
    )?;
    Ok(Beach {
        quads: strip.quads,
        surfaces: strip.surfaces,
        sectors: strip.sectors,
        posts: camp_posts(index, y)?,
    })
}
